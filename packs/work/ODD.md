# work: how a project and its date are modelled

**Purpose.** Forecast whether a project lands by its date, and by how many days it slips
when it does not, from what your finished projects did. A project is rules for dates
plus a fitted model of slip (design §03). Nothing here is a reading of the people on it.
Second, forecast whether a change put up for review is reviewed within two days, from
the reviews in your records and each reviewer's own (#131).

**Entities.** A project (`work/project`), keyed by its tracker id and its name. Its owner
(`work/owned_by`), the team that does the work (`work/staffed_by`) and the meeting that
reviews its date (`work/reviewed_at`) are the people pack's person, team and meeting:
this pack uses that pack and defines none of them again. The project hears what its team
and its review meeting decide. A project may depend on another (`work/depends_on`) and
hears when that one's date is moved.

A change (`work/change`), keyed by its id on the code host, such as `storage/atlas!42`.
Its events name the people pack's person: you, for a review asked of you, and the
reviewer, for your change waiting on one, each known by the email or handle the
host's notice gives.

A document (`work/document`), keyed by its link address and its file name. Nothing about it
is forecast: it ties the records that share it or send it to one card (#184).

**State.** One stated attribute: `planned_days`, the working days its plan gives it from
its start to its date. Everything else is counted from records: when it started, when
its date passed without it, when its date was moved, when it landed.

**Processes.** Four behaviours, one per event they govern, each from the library:

- `work/date_by_plan-v1` (rule, schedule form): its date arrives `planned_days` working
  days after it starts, Monday to Friday in UTC, the time of day kept.
- `work/misses-v1` (fitted, base-rate form): when its date arrives, it has not landed
  with the share of finished projects that missed theirs. Fitted on the fixtures' ten
  finished projects, six of them late: 0.6. Learn's weekly refit of base rates puts the
  share of your own finished projects here.
- `work/slip-v1` (fitted, timing form): once its date has passed without it, it lands
  after a delay drawn from how late finished projects landed: the timing fit on the six
  late projects of the fixtures, in days, over the 90-day window of the days-of-slip
  question. There is no refit of the timing form on your own projects yet.
- `work/reviews-v1` (fitted, timing form): once a review is asked, it is done with the
  chance reviews were done inside two days, after a delay drawn from how long they took:
  the timing fit on the fixtures' 18 review requests, in hours, over the two-day window
  of "reviewed within". A request still open at the as-of time is picked up where it
  stands. A nudge, or a word to the author about when you will review, puts the review
  in front of whoever owes it again: the same timing, drawn afresh.

  A run or a forecast about a change waiting on someone plays that person's own record
  in place of these pooled figures: the share of their requests reviewed inside two
  days, pulled towards the pooled share as if the pool were three more requests, and
  their own delays once three of their reviews fall inside the window. A request is
  answered by the first review of the change after it, and counts as unanswered where
  the change was merged first. A choice that asks someone else is a fresh request to no
  one named, so its runs play the pooled figures.

A project that lands by its date is not given a landing time in a run: a run only shows
whether its date passes without it, and if so, when it lands after.

**Questions.**

- `work/lands_by-v1`: does it land by its date? Opened when it starts. "No" when a record
  shows its date passed without it, "yes" when it lands first. With neither by a year
  on, and every source read that far, it reads "yes". So the tracker's overdue view must
  be among what you import, or a late landing reads as on time. Void if it is dropped.
- `work/slip_days-v1`: how many days after its date does it land? Opened when its date
  passes without it, read in days from the date to the landing. Void if it is dropped, or
  if it has not landed in 90 days.
- `work/reviewed_within-v1`: is the change reviewed within two days? Opened by a request
  to a named reviewer, or by a choice about a review. "Yes" at the first review in the
  window; "no" once every source is read past the window without one. Void if the change
  is merged first.

**Choices.** Start it on its plan (opens "lands by"). Keep its scope and let the date pass
(opens "days of slip"). Ask its owner where it stands. Do nothing for now. A run plays only
what a choice injects: one that injects nothing leaves the project where it is.

For a change: review it now (it is reviewed three hours on), tell its author when you
will review it, hand the review on, nudge the reviewer it waits on, ask someone else,
or leave it for now. Every one opens "reviewed within", so a situation compares them on
that one outcome. An observed review opens nothing: it answers the question.

**Triggers.** `work/date_at_risk-v1`: the tracker moved a project's date later and a day
on it has not landed. It raises a situation that opens "days of slip", with keeping the
scope, asking its owner and doing nothing among the choices. "Days of slip" is a number:
the situation shows its spread for each choice, and commits no forecast. The decision is
due in two days, as is one you describe about a project with no day in your words; the
questions waiting opens keep their own horizons.

`work/review_overdue-v1`: a review asked of you is neither done nor merged a day after
the request. Its choices are reviewing it now, saying when, handing it on and leaving it.
`work/review_stalled-v1`: your change has had no review two days after you asked a named
reviewer. Its choices are nudging the reviewer, asking someone else and waiting. Both
rank their choices on "reviewed within", "yes".

**Sources.** One tracker export, with the columns Key, Summary, Status, Started, Due and
Resolved, read through three column mappings, one per view of it: work in progress
(`work/tracker_started`, a start on its Started date), overdue work
(`work/tracker_overdue`, a missed date on its Due date) and finished work
(`work/tracker_done`, a landing at its Resolved time). The Key column holds the project's
id in the app. A started row opens "lands by", an overdue row settles it "no" and opens
"days of slip", and a finished row settles both.

A code host's notices, read from each message imported from your mail or handed in by
an agent, through six mail layouts: a review asked of you (`work/notice_review_asked`),
your change waiting on a named reviewer (`work/notice_review_waiting`), a review
(`work/notice_reviewed`), a merge (`work/notice_merged`), and a pipeline failing or
passing (`work/notice_check_failed`, `work/notice_check_passed`). They are written for an
invented host that sends from `notices@code.example.invalid` and writes one line a
notice, such as "dan asked you to review storage/atlas!42." Nine more read real mail
(#233), three for GitHub (`work/notice_github_…`: a review asked, a review, a merge) and
six for GitLab (`work/notice_gitlab_…`: one for each event above). GitLab's are known by
the headers GitLab puts on its mail and not by an address, so a self-hosted server is
read as it is. GitHub sends no mail when you ask for a review, and its mail about a
failed workflow names no pull request, so neither is read. Any other host's layouts are
copies of these with its own patterns. A notice read by both routes is one event.

A notice about a change that is not an entity yet is kept as an event and drafts that
change for you to add, with the notice behind it. Once you add it, the notices stored
before are about it.

**Reference data.** `reference/on_time.yaml`: about 30% of 37 psychology honours students
finished their theses by the time they predicted (Buehler, Griffin and Ross 1994, study
1). It is the starting chance of "yes" for "lands by", grounded as assumed and pinned, and
replaced when your own settled projects beat it in a backtest.

**Intake.** One recent project first, in your words: when it was due and when it landed.
Then who owns it and which team does the work, how many working days its plan gave it,
and which meeting reviews its date. Answers make drafts only.

**Fixtures.** An invented storage team, its weekly review, four people, and thirteen
projects from August 2025 to March 2026: ten finished (four by their date, six after it),
one dropped, one in progress, and Atlas, planned and not started. Eighteen changes put up
for review in March 2026, after the seeded run's as-of time: Dan reviews Maya's changes
within hours, Tomas mostly after two days, Ann within a day, and five reviews are asked
of Maya. The seeded run starts Atlas twelve times. Every name, key and date is made up.

**Left out.** Scope, budget, effort and story points; who works on what; why a project
slips; how a slip in one project moves another (a dependent hears of it, and nothing
follows); a project that lands early, which the runs do not date; a choice that changes
a project's chance of missing its date, since both fitted behaviours have nothing a
choice may set; and asking its owner reaching the owner in a run. For a change: what a
review says, whether a failed check delays a review, a review that is asked and then
withdrawn, more than one reviewer on one request, and a change you have not added: its
notices raise nothing until you do.
