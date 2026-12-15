# Exact decimal outcomes

A financial question uses the existing number shape and pinball rule. The
`decimal:` prefix opts the question into exact arithmetic. Use a new version
of the template when changing its representation or unit.

```yaml
question: fx/amount-v1
about: fx/account
answer: {number: {unit: "decimal:USD"}}
horizon: 2d
settle: {latest: {event: transaction, field: amount}}
controlled_by: others
```

## Import and settlement

Use a [statement mapping](../crates/server/tests/fixtures/decimal/sources/statement.yaml)
that names the subject, reads the amount as `type: decimal` and supplies
`currency` as text. Include currency in the identifying columns when
declaring a custom key for a multi-currency file. A single-currency mapping
may supply a constant code. The code is three uppercase ASCII letters.
The kernel checks the format and exact equality. A symbol alone supplies
no code. There is no currency conversion.

The file reader normalises the file's signs, grouping and decimal separator
once. A stored amount matches `-?(0|[1-9][0-9]*)(\.[0-9]+)?`. Zero has no
minus sign. Fractional digits, including trailing zeroes, set the scale.
There is no rounding to minor units or conversion through binary floating
point. Use text cells for spreadsheet inputs that must retain the original
digits.

At the watermark, `latest` takes the last event by time and event ID up
to the due time for this subject, field and currency. A missing or different
currency cannot answer. With no matching event, or a malformed amount on
the latest match, the answer is void as unobservable. A named observer
must return the same unit-bearing value. For example, the stored value
for a withdrawal is `{"unit":"USD","amount":"-12.5000"}`.

Equality uses the exact value and unit. A later reading of `-12.50` USD
keeps the original settlement and score. A changed amount appends a
correction and score, preserving the previous rows for audit. Only the
latest answer counts. Importing the same file again adds no score.

## Forecast and comparison

Use `Question::ask` for simulated logs. It handles decimal observations
and delegates other questions to `api::ask`. Commit and settle through
the usual kernel verbs. The five points are ordered at 10%, 25%, 50%,
75% and 90%. Equal amounts are allowed. For example, a forecast can say

```json
{"decimal":{"unit":"USD","points":["-12.50","0","0.10","1.25","9007199254740993"]}}
```

Interpolation uses the fractional position `(n - 1) × p / 100` in the sorted
sample. For each percentile `p`, let `d` be the observation minus that
point. Sum `p × d` for nonnegative differences and `(100 - p) × -d` for
negative ones, then divide the total by 500. This gives mean pinball loss
in the question's unit. For five quantiles of `9007199254740992` USD and
an observation of `9007199254740993` USD, the loss is
`{"unit":"USD","amount":"0.5"}`.

Interpolation, scoring, baseline means and ranking use ratios of arbitrary
precision integers. Computed decimal strings omit redundant trailing zeroes.
Each individual loss terminates exactly. The three historical baselines
use only matching answers available at commit. A mixed set of decimal
units has no common mean or ranking. Selection keeps the existing fallback
when the shared forecasts cannot be compared.

A playbook lesson gets credit by comparing the exact loss with that row's
own past-frequency baseline. Learning gates that require floating-point
scores exclude decimal questions before splitting the data for evaluation.

## Storage and reporting

SQLite schema 3 keeps the old numeric scores as REAL and exact losses as
JSON text, including the unit. Ordinary numeric forecasts and historical
score values retain their wire formats. Rust callers distinguish
`Loss::Number` and `Loss::Decimal`.

The Ledger's data, the CLI and CSV keep the exact range endpoints, observed
amount and individual loss. In CSV the range and outcome give the unit for
the score and baseline columns. The Ledger screen writes them in the
currency's format: a range in whole units, the rest to its precision. Entity
details write an open forecast's range the same way. The Brier tile excludes
decimal losses.
**Only final display may be lossy.** When printing a mean across forecasts,
allow twelve places beyond the largest input scale and round ties away from
zero. Comparisons always use the unrounded ratio. Never feed formatted
text or a chart coordinate back into storage, settlement or ranking.

The [replay test](../crates/server/tests/decimal.rs) exercises the example
through a CSV mapping, the SQLite ledger, a correction and both exports.
