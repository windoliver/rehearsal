# people: how a person, a team and a meeting are modelled

**Purpose.** Forecast whether and when someone replies to you, and the stance their
reply takes, from what they did before in a like situation. It is a model of your
experience of a few people, not a portrait of them: nothing here is a type, a trait
score, a reading of sincerity or of what someone feels (design §02, §14).

**Entities.** A person (`people/person`), keyed by mail address or handle. A team
(`people/team`) that decides proposals put to it and answers asks put to it, led by a
person (`people/led_by`), and known by its mail or list address, its handle or its
channel. A meeting (`people/meeting`), a recurring sitting where agenda items are
decided or carried over. A person may report to another (`people/reports_to`), belong to
a team and hear its decisions (`people/member_of`), and attend a meeting and hear what
it decides (`people/attends`).

**State.** What a person did is counted from records (`replies`). Three context
variables are stated for the situation a message reaches them in: their load that day,
whether it is outside their working hours (`off_hours`), and whether it is a weekend.
A card holds behaviour by situation, "when this, they do that", each row with a count
and dates; the persona builder and tie strength in `crates/memory` (persona) read it.

**Processes.** A message or a question you send is answered or not, and if answered,
after a delay. Three behaviours govern the reply, one active at a time:

- `people/reply_assumed-v1` (assumed, active): the chance and delay you state, starting
  from published figures for mail (most messages unanswered, median reply 47 minutes,
  90% within a day; Yang 2017, Kooti 2015).
- `people/reply_timing-v1` (fitted, timing form): the chance of a reply inside the
  window and a delay drawn from the person's own heavy-tailed curve.
- `people/reply_in_context-v1` (fitted, regression form): the chance of a reply by the
  situation: outside working hours, at the weekend, under load.

The fitted two are candidates. The weekly refit sets their figures on your history, and
the selection policy makes one active only when its held-out score beats the
assumption's; the simpler wins a tie. A team decides a proposal, and a meeting an agenda
item, with a chance you state: how members' replies become a decision is assumed until a
form for it exists.

An ask to a team (`people/team_asked`) is a message you send in its channel or to its
list address. Its reply (`people/team_replied`) is the first message after that in the
same thread from anyone but you, whether or not you model them as a member; a message a
machine sent is not a reply. When either message names no thread, the next message in
that channel or to that address is taken. These events are the team's own: an ask in its
channel is not an ask to a member, and what a member replies to you elsewhere is not the
team's reply. `people/team_replies-v1` (assumed, active) answers an ask to a team with a
chance and after a delay you state. **This is an assumption.** No published figures for
teams were found, so it starts from the ones stated for one person: half answered, about
an hour later. When candidates are compared, each is played at the share of your own
past asks they answered, in place of that chance.

**Questions.** Do they reply within two days (yes or no, silence included)? Does anyone
on the team reply within two days, with the same outcomes and window? How many hours
until they reply? What stance does the reply take, 1 to 5? Does the team decide a
proposal, hold it over, or reach no decision? Is a meeting item decided, carried over,
or left with no decision? Stance is the one question no predicate settles: it names the
rubric `people/stance`, and the judge (`crates/judge`) reads the reply against it. One
judged settlement in twenty is put to you, and a rubric version that agrees with you
less than 85% of the time stops settling until it is revised.

**Choices.** For each kind, asking them and doing nothing are always among the choices,
beside the action itself: send the message now, put the proposal, raise the item.

**Triggers.** They asked you for something and two days on you have not answered (a
situation). You wrote to them and two days on no reply has come (a check-in).

**Intake.** One recent episode first, in your words, then up to four specific
questions. Answers make drafts only.

**Fixtures.** An invented office: two people, a team and a weekly meeting, a fortnight
of messages, two asks to the team of which one was answered, and a seeded run of sending
one message. `records.yaml` holds the text of the replies the judge reads, and
`judge.yaml` what the judge said of each, so the stance cases settle on stored replies
with no model. Every name and text is invented.

**Left out.** Character, personality types and trait scores (off; never from a few
messages), signs of lying, feelings, the voice form that writes replies (4.1), the work
and money kinds (5.1, 5.2), and whether a promise was kept (4.4).
