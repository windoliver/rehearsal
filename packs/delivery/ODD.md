# Delivery pack, in the ODD protocol

What the delivery pack models, in the ODD protocol (Grimm 2020). The engine it runs on
is described in [`docs/ODD.md`](../../docs/ODD.md). This is the fourth pack (package
5.3). It was written from the published contract alone: the kernel's API and schema, the
shipped forms, the column mappings and the trigger templates. It uses no other pack.

## Pack 0.1.1

### Purpose

When a supplier has quoted for an order and you have not placed it, compare four
choices by arrival time. Place it today, place it in a week, ask the supplier to
confirm the lead time, or hold the order.
For each choice the pack reports the share of runs in which the goods arrive within 14
days, how many days they take, and whether the order is received, cancelled or still
open after 30 days.

### Entities

- **Supplier** (`delivery/supplier`): a business you buy from, keyed by its id and name.
  It has two counts from your records: orders placed with it and deliveries received.
- **Order** (`delivery/order`): one purchase order, keyed by its order number. Its one
  attribute is the lead time the supplier quoted, in days, read from the latest quote.
- **Placed with** (`delivery/placed_with`): links an order to its supplier.
- **Events**: `quoted` (the quoted lead time in days), `ordered` (quantity), `received`
  (quantity) and `cancelled`, each naming the order and its supplier.
- **Scales**: time in whole seconds, lead times in days.

### Process and scheduling

A run starts from the choice. Placing the order puts `ordered` on the clock, today or in
seven days. When it arrives, the lead-time behaviour reacts once:

- With probability 0.96 the goods arrive at all.
- If they do, `received` comes after a delay drawn around the order's quoted lead time.
  The spread is the reference table's: for a five-day quote, between 4 and 11 days for
  80% of orders, most likely 5. A delay below zero is held at zero.

Asking adds a `question` event about the order. Holding adds no event. Neither
choice places an order. Both show zero arrivals until a separate purchase is
made. The pack makes no prediction about the supplier's answer.

### Design concepts

- **Grounding.** The lead time is **assumed**. It starts from the reference table
  `delivery/lead_time_slip_2026`, whose figures are invented starting values with no
  survey behind them. The quote itself is **observed**, from your quotes export.
- **Who controls the outcome.** The supplier controls when goods arrive (`others`). You
  and the supplier both control how an order ends, because you can cancel it (`both`).
- **Settling.** Every question settles on a kernel predicate over your own records:
  `event_by` (received within 14 days), `time_to` (days until received) and `first_of`
  (received, cancelled or open). A cancellation voids the first two.

### Initialisation

The world is the suppliers and orders in your data folder. A run reads the observed log
up to its as-of time, which supplies each order's quote.

### Input data

Three layouts read a purchasing spreadsheet's exports: quotes (`delivery/quotes_csv`),
orders (`delivery/orders_csv`) and goods receipts (`delivery/receipts_csv`). Each row names
the order and the supplier. No layout reads cancellations yet.

The trigger `delivery/quote_unplaced` raises the decision when a quote is three days old
and the order has not been placed. The decision is due in two days, as is one you describe
about an order with no day in your words.

### Submodels

- `delivery/lead_time-v1`: the `stated_range` form, grounded as assumed. It reacts to
  `ordered` and emits `received`.

### Left out

These are not modelled. The first three are things the design's delivery example names.
Writing this pack against kernel 0.1 found that a run started only from what its choice
put on the clock. Kernel 1.0 also carries what the history left under way, for a
behaviour that says `resumes: true`. This pack's lead time does not resume yet, so its
runs are the same on either kernel.

- **Waiting on an order already placed.** The pack makes its decision before the order is
  placed, where doing nothing correctly means nothing arrives. A "wait" on an order in
  transit needs the lead time to resume; that is a later version of this pack.
- **Chasing, or paying for faster shipping.** A choice that sets the lead time's delay
  would change an order in transit once the lead time resumes, but the delay counts from
  the day the order was placed. A choice still cannot both place an order and set an
  input.
- **Reordering from another supplier, or splitting an order.** A choice changes one
  entity, and the events it injects name only that entity. Kernel 1.0 keeps this limit.
- **Stock running out.** The pack has no stock kind. A draw-down already under way would
  need a behaviour that resumes.
- **Carriers, customs, partial deliveries, prices and payment terms.**
- **A fitted lead time.** It needs your own receipts and a backtest. Until one beats the
  reference table, the assumed range stands.
