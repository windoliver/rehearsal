#!/usr/bin/env python3
"""Write the Outlook data file fixtures and a broken twin. Standard library only.

    python3 crates/sources/tests/fixtures/make/make_pst.py

The file follows the MS-PST specification: a Unicode PST with no block encoding, one
leaf page each for the node and block B-trees, and one allocation map page. It holds

    (root)
      Top of Outlook data file
        Inbox        m1 of mail/plain.mbox, and a contact
        Sent Items   Sam's reply, as in mail/takeout.mbox

and a second file, mail/offers.pst, whose Inbox holds two offers from a shop and a mail
from Ada, each with the internet headers Outlook keeps beside a message.

Everything in it is invented. The output is the same bytes on every run.
"""

import datetime
import os
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.dirname(HERE)

# Property types (MS-OXCDATA 2.11.1).
PT_LONG = 0x0003
PT_BOOLEAN = 0x000B
PT_UNICODE = 0x001F
PT_SYSTIME = 0x0040
PT_BINARY = 0x0102

# Node id types (MS-PST 2.2.2.1).
NID_TYPE_INTERNAL = 0x01
NID_TYPE_NORMAL_FOLDER = 0x02
NID_TYPE_NORMAL_MESSAGE = 0x04
NID_TYPE_HIERARCHY_TABLE = 0x0D
NID_TYPE_CONTENTS_TABLE = 0x0E
NID_TYPE_RECIPIENT_TABLE = 0x12

NID_MESSAGE_STORE = 0x21
NID_ROOT_FOLDER = 0x122
NID_RECIPIENT_TABLE = 0x692

AMAP_OFFSET = 0x4400
PAGE = 512
RECORD_KEY = b"invented-store-1"  # 16 bytes


def crc(data):
    """The MS-PST CRC: CRC-32 with no inversion at either end."""
    return zlib.crc32(data, 0xFFFFFFFF) ^ 0xFFFFFFFF


def signature(ib, bid):
    v = (ib ^ bid) & 0xFFFFFFFF
    return ((v >> 16) ^ v) & 0xFFFF


def nid(kind, index):
    return (index << 5) | kind


def with_kind(node, kind):
    return (node & ~0x1F) | kind


def filetime(iso):
    when = datetime.datetime.fromisoformat(iso.replace("Z", "+00:00"))
    since = when - datetime.datetime(1601, 1, 1, tzinfo=datetime.timezone.utc)
    return (since.days * 86400 + since.seconds) * 10_000_000


def encode(kind, value):
    if kind == PT_UNICODE:
        assert value, "an empty string would be a free heap slot"
        return value.encode("utf-16-le")
    if kind == PT_SYSTIME:
        return struct.pack("<q", filetime(value))
    if kind == PT_BINARY:
        return bytes(value)
    raise ValueError(kind)


def numeric(record):
    """B-tree records sort by their key as a number, not by its little-endian bytes."""
    return int.from_bytes(record[0], "little")


def entry_id(node):
    return struct.pack("<I", 0) + RECORD_KEY + struct.pack("<I", node)


# --- The lists, tables and properties layer (MS-PST 2.3) --------------------------------


class Heap:
    """A heap-on-node that fits in one data block."""

    def __init__(self, client_signature):
        self.client = client_signature
        self.allocations = []

    def alloc(self, data=b"\0"):
        self.allocations.append(bytes(data))
        return len(self.allocations) << 5  # hidIndex is one-based, hidBlockIndex 0

    def set(self, hid, data):
        self.allocations[(hid >> 5) - 1] = bytes(data)

    def tree(self, key_size, value_size, records):
        """A BTree-on-heap with one leaf level; returns the HID of its header."""
        header = self.alloc()
        root = self.alloc(b"".join(k + v for k, v in sorted(records, key=numeric))) if records else 0
        self.set(header, struct.pack("<BBBBI", 0xB5, key_size, value_size, 0, root))
        return header

    def bytes(self, user_root):
        body = bytearray(12)
        offsets = []
        for a in self.allocations:
            assert a, "an empty allocation reads as a free slot"
            offsets.append(len(body))
            body += a
        offsets.append(len(body))
        if len(body) % 2:
            body += b"\0"
        page_map = len(body)
        body += struct.pack("<HH", len(self.allocations), 0)
        body += b"".join(struct.pack("<H", o) for o in offsets)
        body[0:12] = struct.pack("<HBBII", page_map, 0xEC, self.client, user_root, 0)
        return bytes(body)


def property_context(props):
    """props: (property id, type, value). Values of four bytes or less live in the record."""
    heap = Heap(0xBC)
    header = heap.alloc()
    records = []
    for prop_id, kind, value in props:
        if kind == PT_LONG:
            hnid = value & 0xFFFFFFFF
        elif kind == PT_BOOLEAN:
            hnid = 1 if value else 0
        else:
            hnid = heap.alloc(encode(kind, value))
        records.append((struct.pack("<H", prop_id), struct.pack("<HI", kind, hnid)))
    root = heap.alloc(b"".join(k + v for k, v in sorted(records, key=numeric)))
    heap.set(header, struct.pack("<BBBBI", 0xB5, 2, 6, 0, root))
    return heap.bytes(header)


def table_context(columns, rows):
    """columns: (property id, type) after the row id and version; rows: (row id, {id: value})."""
    heap = Heap(0x7C)
    info = heap.alloc()
    size = {PT_LONG: 4, PT_UNICODE: 4, PT_BINARY: 4, PT_SYSTIME: 8, PT_BOOLEAN: 1}
    every = [(0x67F2, PT_LONG), (0x67F3, PT_LONG)] + list(columns)
    bit = {prop_id: i for i, (prop_id, _) in enumerate(every)}
    offset, place = 8, {}
    for width in (8, 4, 2, 1):
        for prop_id, kind in every[2:]:
            if size[kind] == width:
                place[prop_id] = offset
                offset += width
        if width == 4:
            end4 = offset
        if width == 2:
            end2 = offset
    end1 = offset
    end_bitmap = end1 + (len(every) + 7) // 8
    place[0x67F2], place[0x67F3] = 0, 4

    matrix = bytearray()
    for row_id, values in rows:
        row = bytearray(end_bitmap)
        struct.pack_into("<II", row, 0, row_id, 0)
        present = [0x67F2, 0x67F3]
        for prop_id, kind in every[2:]:
            if prop_id not in values:
                continue
            value = values[prop_id]
            if kind == PT_LONG:
                struct.pack_into("<I", row, place[prop_id], value & 0xFFFFFFFF)
            elif kind == PT_BOOLEAN:
                row[place[prop_id]] = 1 if value else 0
            elif kind == PT_SYSTIME:
                struct.pack_into("<q", row, place[prop_id], filetime(value))
            else:
                struct.pack_into("<I", row, place[prop_id], heap.alloc(encode(kind, value)))
            present.append(prop_id)
        for prop_id in present:
            row[end1 + bit[prop_id] // 8] |= 0x80 >> (bit[prop_id] % 8)
        matrix += row

    row_index = heap.tree(4, 4, [(struct.pack("<I", r), struct.pack("<I", i)) for i, (r, _) in enumerate(rows)])
    hnid_rows = heap.alloc(matrix) if rows else 0
    descriptors = b"".join(
        struct.pack("<HHHBB", kind, prop_id, place[prop_id], size[kind], bit[prop_id])
        for prop_id, kind in sorted(every, key=lambda c: (c[0] << 16) | c[1])
    )
    heap.set(info, struct.pack("<BBHHHHIII", 0x7C, len(every), end4, end2, end1, end_bitmap,
                               row_index, hnid_rows, 0) + descriptors)
    return heap.bytes(info)


# --- The node database layer (MS-PST 2.2) -----------------------------------------------


class Pst:
    def __init__(self):
        self.blocks = []  # (bid, data)
        self.nodes = []  # (nid, bid data, bid sub, nid parent)
        self.next_block = 4

    def block(self, data, internal=False):
        bid = self.next_block | (2 if internal else 0)
        self.next_block += 4
        self.blocks.append((bid, bytes(data)))
        return bid

    def node(self, node, data, parent=0, sub_nodes=None):
        sub = 0
        if sub_nodes is not None:
            entries = [(n, self.block(d), 0) for n, d in sorted(sub_nodes)]
            body = struct.pack("<BBHI", 0x02, 0, len(entries), 0)
            body += b"".join(struct.pack("<QQQ", *e) for e in entries)
            sub = self.block(body, internal=True)
        self.nodes.append((node, self.block(data), sub, parent))

    def bytes(self):
        out = bytearray(AMAP_OFFSET + PAGE)
        placed = []  # (bid, ib, cb)
        for bid, data in self.blocks:
            ib = len(out)
            size = (len(data) + 16 + 63) // 64 * 64
            trailer = struct.pack("<HHIQ", len(data), signature(ib, bid), crc(data), bid)
            out += data + b"\0" * (size - 16 - len(data)) + trailer
            placed.append((bid, ib, len(data)))
        out += b"\0" * (-len(out) % PAGE)

        def btree_page(kind, entries, entry_size, max_entries, bid):
            ib = len(out)
            body = b"".join(entries).ljust(488, b"\0")
            body += struct.pack("<BBBBI", len(entries), max_entries, entry_size, 0, 0)
            trailer = struct.pack("<BBHIQ", kind, kind, signature(ib, bid), crc(body), bid)
            out.extend(body + trailer)
            return bid, ib

        nbt = btree_page(0x81, [struct.pack("<QQQII", *n, 0) for n in sorted(self.nodes)], 32, 15, 1)
        bbt = btree_page(0x80, [struct.pack("<QQHHI", bid, ib, cb, 2, 0) for bid, ib, cb in sorted(placed)],
                         24, 20, 2)
        eof = len(out)

        # The allocation map: one bit per 64 bytes from its own page on, first slot first.
        slots = (eof - AMAP_OFFSET) // 64
        bitmap = bytearray(496)
        for slot in range(slots):
            bitmap[slot // 8] |= 0x80 >> (slot % 8)
        amap_trailer = struct.pack("<BBHIQ", 0x84, 0x84, 0, crc(bytes(bitmap)), AMAP_OFFSET)
        out[AMAP_OFFSET:AMAP_OFFSET + PAGE] = bytes(bitmap) + amap_trailer

        nids = [0x400] * 32
        nids[NID_TYPE_NORMAL_FOLDER] = 0x404
        nids[NID_TYPE_NORMAL_MESSAGE] = 0x10004
        nids[8] = 0x8000
        root = struct.pack("<IQQQQQQQQBBH", 0, eof, AMAP_OFFSET, (496 * 8 - slots) * 64, 0,
                           nbt[0], nbt[1], bbt[0], bbt[1], 0x02, 0, 0)
        middle = struct.pack("<HHHBBIIQQI", 0x4D53, 23, 19, 0x01, 0x01, 0, 0, 0, 3, 1)
        middle += b"".join(struct.pack("<I", n) for n in nids)
        middle += struct.pack("<Q", 0) + root + struct.pack("<I", 0)
        middle += b"\xff" * 128 + b"\xff" * 128
        middle += struct.pack("<BBHQ", 0x80, 0x00, 0, self.next_block)
        assert len(middle) == 516
        header = b"!BDN" + struct.pack("<I", crc(middle[:471])) + middle
        header += struct.pack("<I", crc(middle)) + b"\0" * 36
        out[0:len(header)] = header
        return bytes(out)


# --- The messaging layer (MS-PST 2.4) ---------------------------------------------------

RECIPIENT_COLUMNS = [
    (0x0C15, PT_LONG),     # PidTagRecipientType
    (0x3001, PT_UNICODE),  # PidTagDisplayName
    (0x3002, PT_UNICODE),  # PidTagAddressType
    (0x3003, PT_UNICODE),  # PidTagEmailAddress
    (0x39FE, PT_UNICODE),  # PidTagSmtpAddress
]
TO, CC = 1, 2


def recipient(kind, name, address_type, address, smtp):
    return {0x0C15: kind, 0x3001: name, 0x3002: address_type, 0x3003: address, 0x39FE: smtp}


def folder(pst, node, parent, name, count, children=None, contents=None):
    props = [(0x3602, PT_LONG, count), (0x3603, PT_LONG, 0), (0x360A, PT_BOOLEAN, bool(children))]
    if name:
        props.append((0x3001, PT_UNICODE, name))
    pst.node(node, property_context(props), parent)
    if children is not None:
        pst.node(with_kind(node, NID_TYPE_HIERARCHY_TABLE),
                 table_context([], [(c, {}) for c in children]))
    if contents is not None:
        pst.node(with_kind(node, NID_TYPE_CONTENTS_TABLE),
                 table_context([], [(m, {}) for m in contents]))


def message(pst, node, parent, props, recipients):
    rows = [(i, r) for i, r in enumerate(recipients)]
    pst.node(node, property_context(props), parent,
             sub_nodes=[(NID_RECIPIENT_TABLE, table_context(RECIPIENT_COLUMNS, rows))])


def archive():
    pst = Pst()
    top = nid(NID_TYPE_NORMAL_FOLDER, 0x401)
    inbox = nid(NID_TYPE_NORMAL_FOLDER, 0x402)
    sent = nid(NID_TYPE_NORMAL_FOLDER, 0x403)
    m1 = nid(NID_TYPE_NORMAL_MESSAGE, 0x10001)
    card = nid(NID_TYPE_NORMAL_MESSAGE, 0x10002)
    m2 = nid(NID_TYPE_NORMAL_MESSAGE, 0x10003)

    pst.node(NID_MESSAGE_STORE, property_context([
        (0x0FF9, PT_BINARY, RECORD_KEY),          # PidTagRecordKey
        (0x3001, PT_UNICODE, "Outlook data file"),
        (0x35E0, PT_BINARY, entry_id(top)),       # PidTagIpmSubTreeEntryId
    ]))
    folder(pst, NID_ROOT_FOLDER, NID_ROOT_FOLDER, None, 0, children=[top])
    folder(pst, top, NID_ROOT_FOLDER, "Top of Outlook data file", 0, children=[inbox, sent])
    folder(pst, inbox, top, "Inbox", 2, contents=[m1, card])
    folder(pst, sent, top, "Sent Items", 1, contents=[m2])

    message(pst, m1, inbox, [
        (0x001A, PT_UNICODE, "IPM.Note"),
        (0x0037, PT_UNICODE, "Pump schedule"),
        (0x0039, PT_SYSTIME, "2026-12-08T10:43:12Z"),   # PidTagClientSubmitTime
        (0x0E06, PT_SYSTIME, "2026-12-08T10:43:20Z"),   # PidTagMessageDeliveryTime
        (0x0E07, PT_LONG, 0x01),                         # PidTagMessageFlags: read
        (0x0C1A, PT_UNICODE, "Ada Quill"),
        (0x0C1E, PT_UNICODE, "SMTP"),
        (0x0C1F, PT_UNICODE, "Ada@Example.org"),
        (0x5D01, PT_UNICODE, "Ada@Example.org"),         # PidTagSenderSmtpAddress
        (0x1035, PT_UNICODE, "<m1.ada@example.org>"),
        (0x1000, PT_UNICODE, "Hi Sam,\r\n\r\nCan we move the pump check to Thursday? The tank is at "
                             "30 litres — we have time.\r\nFrom what I saw it fills in about three "
                             "hours.\r\n\r\nAda\r\n"),
    ], [
        recipient(TO, "Sam Ferro", "SMTP", "sam@example.com", "sam@example.com"),
        recipient(CC, "Ben Marsh", "EX", "/O=INVENTED/OU=EXCHANGE/CN=RECIPIENTS/CN=BEN", "ben@example.net"),
    ])
    message(pst, card, inbox, [
        (0x001A, PT_UNICODE, "IPM.Contact"),
        (0x0037, PT_UNICODE, "Ben Marsh"),
        (0x3001, PT_UNICODE, "Ben Marsh"),
    ], [])
    message(pst, m2, sent, [
        (0x001A, PT_UNICODE, "IPM.Note"),
        (0x0037, PT_UNICODE, "\x01\x04Re: Pump schedule"),  # a subject with its prefix marked
        (0x0039, PT_SYSTIME, "2026-12-08T11:02:40Z"),
        (0x0E07, PT_LONG, 0x01 | 0x20),                  # read, and from me
        (0x0C1F, PT_UNICODE, "sam.ferro.home@example.com"),
        (0x5D01, PT_UNICODE, "sam.ferro.home@example.com"),
        (0x1035, PT_UNICODE, "<m2.sam@example.com>"),
        (0x1039, PT_UNICODE, "<m1.ada@example.org>"),    # PidTagInternetReferences
        (0x1042, PT_UNICODE, "<m1.ada@example.org>"),    # PidTagInReplyToId
        (0x1000, PT_UNICODE, "Thursday works. I will bring the log.\r\n"),
    ], [
        recipient(TO, "Ada Quill", "SMTP", "ada@example.org", "ada@example.org"),
    ])
    return pst.bytes()


def offers():
    """Mail that came over the internet, with its headers as Outlook keeps them."""
    pst = Pst()
    top = nid(NID_TYPE_NORMAL_FOLDER, 0x401)
    inbox = nid(NID_TYPE_NORMAL_FOLDER, 0x402)
    items = [nid(NID_TYPE_NORMAL_MESSAGE, 0x10001 + i) for i in range(3)]
    pst.node(NID_MESSAGE_STORE, property_context([
        (0x0FF9, PT_BINARY, RECORD_KEY),
        (0x3001, PT_UNICODE, "Outlook data file"),
        (0x35E0, PT_BINARY, entry_id(top)),
    ]))
    folder(pst, NID_ROOT_FOLDER, NID_ROOT_FOLDER, None, 0, children=[top])
    folder(pst, top, NID_ROOT_FOLDER, "Top of Outlook data file", 0, children=[inbox])
    folder(pst, inbox, top, "Inbox", 3, contents=items)
    shop = "offers@lantern-shop.test"
    leave = "List-Unsubscribe:\r\n <https://lantern-shop.test/leave?u=1>\r\n"
    mail = [
        # An older Outlook puts a line of its own above the headers.
        (shop, "Two lanterns for one", "Two lanterns for one.",
         "Microsoft Mail Internet Headers Version 2.0\r\n" + leave),
        (shop, "Last day", "Last day for lanterns.",
         leave + "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"),
        ("ada@example.org", "Lanterns", "Shall we buy the lanterns?", ""),
    ]
    for n, (node, (sender, subject, body, more)) in enumerate(zip(items, mail)):
        message(pst, node, inbox, [
            (0x001A, PT_UNICODE, "IPM.Note"),
            (0x0037, PT_UNICODE, subject),
            (0x0039, PT_SYSTIME, f"2026-12-08T10:0{n}:00Z"),
            (0x007D, PT_UNICODE, more + f"From: {sender}\r\nTo: sam@example.com\r\n"
                                        f"Subject: {subject}\r\n\r\n"),  # PidTagTransportMessageHeaders
            (0x0E07, PT_LONG, 0x01),
            (0x0C1F, PT_UNICODE, sender),
            (0x5D01, PT_UNICODE, sender),
            (0x1035, PT_UNICODE, f"<o{n}@example.org>"),
            (0x1000, PT_UNICODE, body + "\r\n"),
        ], [recipient(TO, "Sam Ferro", "SMTP", "sam@example.com", "sam@example.com")])
    return pst.bytes()


def write(rel, data):
    path = os.path.join(FIXTURES, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


pst = archive()
write("mail/archive.pst", pst)
write("mail/offers.pst", offers())
write("broken/archive-truncated.pst", pst[: len(pst) // 2])
