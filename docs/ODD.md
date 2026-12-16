# The model, in the ODD protocol

How Rehearsal plays a choice forward, described in the ODD protocol (Grimm 2020), one
section per engine version. The engine version is the kernel's (`kernel::KERNEL_VERSION`);
a frame records it, so a forecast can be read against the section of the engine that
made it. What a field models (people, work, money) is in each pack's own `ODD.md`; this
file covers the engine and the run sets around it (package 4.1), which every pack
shares.

## Engine 1.0.0

The contract frozen at 1.0. A run is played as in 0.1.0 below, with one change: it
carries what the history left under way. Each part says what differs.

### Purpose

As in 0.1.0.

### Entities

As in 0.1.0. A behaviour definition may also say `resumes: true`, so that a run picks it
up where the history left it.

### Scheduling

As in 0.1.0, with one step before the first:

0. For every entity, in name order, and every active behaviour of its kind that resumes,
   in the order of the behaviours' ids: the latest event in the history that reaches the
   entity and that the behaviour listens for is played again, on the view the entity had
   then, unless an event of a type the behaviour emits has reached the entity since. What
   it returns must land at or after the as-of time, because an event before it did not
   happen: a draw that does not is drawn again, up to 1,000 times, and if none does,
   nothing is carried. What is kept is checked as in step 5 and queued.

### Initialisation

As in 0.1.0.

### Inputs

As in 0.1.0. A choice that sets an input of a behaviour that resumes changes what that
behaviour carries for the choice's subject.

### Submodels

As in 0.1.0.

### Left out

As in 0.1.0. A behaviour that resumes picks up only its latest trigger. A choice still
cannot both inject events and set an input, and the events it injects name only its
subject, so a choice cannot involve a second entity.

## Engine 0.1.0

### Purpose

Compare choices you could make by playing each forward many times on a world built from
your own records, and report, for each choice, the share of runs in which each outcome
happened. The output is a share of runs, never a chance: one run shows what is
plausible, not what is probable. When one stated chance alone decides an outcome, the
figure shown is that starting estimate worked out, the same for every seed, since a share
of 40 runs would only add sampling noise to it. The model is a tool for ranking choices,
so the order of the choices is the result to read, not the size of the gaps between them.

### Entities

- **Entities** of the kinds a pack declares (a person, a team, a meeting), each with
  stated attributes and keys. Nothing is a type or a trait score.
- **Relations** between entities, each holding over a time span. A relation type names
  the event types it carries: an event reaches an entity when it names the entity, or
  names one the entity is related to by a relation that carries it at that time.
- **Events**: what happened, when, to whom, with typed fields. The observed log holds
  the events read from your sources; a run adds its own.
- **Behaviours**: what an entity does when an event reaches it. Each behaviour is built
  from a form: rule, fitted, assumed or voice. A pack's behaviour definitions name the
  form, its parameters and the event types it may emit.
- **Questions**: what is measured at the end of a run, opened by the choice, each with
  an observer that reads the run's log.
- **Scales.** Time is in whole seconds. A run lasts from the frame's as-of time to its
  horizon, by default the latest due time of the questions the choices open.

### Scheduling

One run is a discrete-event loop:

1. The choice's injected events are queued at their times after the as-of time.
2. The earliest event is taken from the queue. Ties at one time are broken by a draw
   from the run's generator, then by the order of pushing, so the order is the same for
   the same seed.
3. An event past the horizon is not played.
4. The event is routed to every entity it reaches, in name order. For each, every active
   behaviour of its kind that listens for the event's type reacts, in the order of the
   behaviours' ids, on the entity's view: the history and the run so far, cut to the
   events that reach it.
5. What a behaviour returns is checked against what it declared (types, entities in the
   world, fields, not before the trigger) and queued.
6. The event joins the run's log.

The game master is the router plus the rule behaviours of whatever an action touches: a
voice behaviour says what an entity intends in words and names one action; code decides
what that action changes. An action that is not among the behaviour's declared events,
or "nothing", is refused and the run fails, visibly.

A comparison checks the two highest weighted scores after 40, 80, 120, 160 and
200 base runs per choice. Ties in the sample averages preserve the requested order
for display. At each check, match choices by run number. Apply the same outcome
weights and shrinkage as in the displayed scores, using the record at the frame's
cut. Subtract the runner-up's score from the leader's on each pair. Resample the
pairs with replacement 4,000 times to form a central 99% percentile interval on
the mean difference. The simulation order clears only if the lower endpoint is
positive. If every pair scored alike, stop without an order. Otherwise add another
batch until the cap. A failed base run, a partial job or a custom cap between
checks cannot establish a lead.

The 99% level applies to one comparison at one look. Repeated looks and selection
among several choices preclude a blanket 99% accuracy claim. A recommendation
also requires the scored record, baseline, sensitivity and disclosure checks.
Standalone estimates with no second choice retain the five-point precision target
on the 80% share interval.

Then come the sensitivity runs: each choice again at the low and at the high end of the
weakest input's range, on the same run numbers. Every run is a seed on the server's job
table: a seed whose run fails is tried once more on the same seed, then shown in the
"failed" share. A run set that runs out of budget pauses as "needs budget" and resumes
from where it stopped when the budget is raised.

### Initialisation

- **World**: the packs in the data folder, their kinds, behaviours and questions, and the
  entities stored for those kinds.
- **History**: every observed event that happened before the as-of time and was
  recorded by the frame's cut, with replaced versions collapsed.
- **Generator**: ChaCha8, seeded with the frame's seed, one stream per run number. The
  same frame and run number give the same log.
- **Frame**: as-of time, cut, horizon, seed, and the setup key (question template,
  behaviours with their versions, model and prompt versions when a voice behaviour is
  in the setup).

### Inputs

No input changes during a run. What a run reads is fixed at its start:

- The observed log, as cut above.
- The parameters of each behaviour: stated by you (assumed), fitted on your history by
  the weekly refit (fitted), or written in a rule table (rule). A choice may set only
  the inputs a behaviour lists as settable.
- For a voice behaviour, a card per entity: the persona rows and beliefs memory holds,
  kept only when every record behind them reaches that entity, and the texts of the
  records in its view. A record no relation carries to a person is not in that person's
  prompt.
- Model replies, through the gateway, cached under a hash of the call, model and seed.
  A run set replayed from the cache makes no model call.

### Submodels

- **Rule forms** (`arithmetic`, `schedule`, `stock_flow`): what follows rules, such as
  balances and calendars.
- **Fitted forms** (`base_rate`, `timing`, `regression`): whether and when something
  happens, from your history.
- **Assumed form** (`stated_range`): a chance and a delay you state, for what there are
  no data on. Its `measure` names the uncertain one for the reader and changes no run.
- **Voice form** (`voice`): what an entity says, from a language model. Each reaction
  draws, from the run's generator and in this order, one of several prompt wordings
  (two normally, four when sampling wider), a model tier (one normally, a second model
  when sampling wider) and the call's seed. Temperature is not used. The reply names
  what the entity does and what it says; the event comes after the behaviour's stated
  delay.
- **Answers**: each question's observer reads the run's log: a value, not yet, or void.
- **Shares**: per choice and question, the share of ended runs giving each outcome, with
  failed runs counted in a separate "failed" share and in no outcome.
- **Shrinkage**: every choice's share shrinks toward one anchor, your record on the
  template (its base rate), by one weight, 20 / (20 + scored forecasts). With no scored
  forecast on the template, nothing is shrunk, and the result says so.
- **Interval**: 80%, from resampling the runs, shrunk as the share is, then widened on
  each side by the calibration error of your past forecasts on the template.
- **Score of a choice**: the sum, over the outcomes you weigh, of the weight times the
  shrunk share. The lead is the highest score.
- **Paths**: runs are grouped by the sequence of event types and entities they produced,
  and the result names the first step at which the groups part.
- **Sensitivity**: whether the lead holds at either end of the weakest input's range,
  and whether doubling any one weight changes it.

### Left out

Chat turns between entities (package 4.3), choosing what to simulate (4.2), committing
forecasts from a run set (4.2), and applying a calibration map to shares: the
calibration error only widens the interval.
