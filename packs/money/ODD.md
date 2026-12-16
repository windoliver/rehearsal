# money: how an account and a contract are modelled

**Purpose.** Forecast an account's balance by a date, whether it goes under the floor
you set, and what a contract charges once it renews, from your own statements and
payment histories. An account is a stock with monthly flows: rules for adding money up,
and a fitted model of how much moves each month (design §03). A contract is a price that
moves at renewal by a fitted amount, under a ceiling a rule sets. Nothing here reads why
money moves, and no code path moves money: the pack only reads files you import.

**Entities.** An account (`money/account`), keyed by the account number its bank writes
and a name, such as a checking account. A contract (`money/contract`), keyed by the
payee its provider writes and a name, such as a broadband plan, a power tariff or a
lease. The pack uses no other pack, and has no relations: transfers between your own
accounts are two movements, not one.

**State.** Every amount is a decimal string, such as `-1234.50`, from the file to the
score; none is a float. An account's `balance` and `currency` are its latest balance's,
from a statement or the bank's balance history. Its `floor` is stated: the least you want
in it, such as three months of your spending. Its `cut` is the latest cut you chose. A
contract's `payment` and `currency` are its latest charge's; its `ceiling` is stated, the
most it may charge after renewal, from its terms or a rule such as a rent cap.

**Processes.** Five behaviours, each from the library, three on an account and two on a
contract. A month is a twelfth of a 365-day year.

- `money/net_flow-v1` (fitted, amount form): over the month after each balance, money in
  less money out is drawn from the fit's knots and rounded once to the cent, plus any cut
  you chose. Fitted on the eleven monthly net flows between the fixtures' month-end
  balances, and drawn in US dollars, as they are; so an account's first statement plays
  a month too. There is no refit of the amount form on your own statements yet; one fit
  serves every account.
- `money/next_balance-v1` (rule, arithmetic form with a currency): a month after each
  flow, the balance is the balance it had plus that flow, added exactly.
- `money/cash_flow-v1` (rule, stock-and-flow form): the balance is the stock and the
  month's flow its inflow. When the flow carries the balance to the floor inside the
  month, the balance goes under the floor then, read linearly through the month; a
  crossing later than the month is left to the next month's flow. It marks the balance
  reaching the floor, so an account already under its floor would read as reaching it on
  the way back up; the trigger that uses it fires only while the account is above it.
- `money/rise-v1` (fitted, amount form): when a contract renews, its price moves by an
  amount drawn from the eleven rises of the fixtures' renewals, the first charge after a
  renewal less the last before it. One fit across contracts, so a lease and a phone plan
  draw from the same rises.
- `money/price_by_rule-v1` (rule, arithmetic form with a currency): the contract charges
  its price plus the rise, never above its ceiling; with no ceiling stated, none binds.

A run starts from what a choice puts on the clock. A balance with no amount marks a month
starting, and the latest known balance stands; a run with no balance before it plays
nothing. The money view on Compare starts every drafted choice's runs the same way, so
"do nothing" shows the months as they run.

**Questions.**

- `money/balance_on-v1`: what is its balance 35 days on? Opened when a statement's
  balance arrives, it settles on the latest balance by then, once every source is read
  past that date: in practice the statement after next. An amount in US dollars; a
  balance in another currency does not answer it.
- `money/under_floor_by-v1`: does it go under your floor in the next 90 days? "Yes" on the
  bank's floor alert, "no" once every source is read 90 days on without one. So the floor
  alerts must be among what you import, set at the floor you stated, or a dip under the
  floor reads as none.
- `money/charge_after-v1`: what does a contract charge in the 45 days after it comes up
  for renewal? Opened by a renewal notice, settled on the latest charge by then.

**Choices.** For an account: cut back by 250.00 a month from now, ask whoever shares it
where it stands first, or do nothing for now. For a contract: let it renew, ask the
provider first, or do nothing. An observed statement balance stands where an account's
choice would start the month, and an observed renewal notice where letting it renew
would, so each opens that choice's questions.

**Triggers.** `money/running_low-v1`: the bank warned that an account's balance fell under
the warning level you set with it, and a day on it has not gone under your floor. It
raises a situation that opens "under the floor in 90 days" and "its balance 35 days on",
with cutting back, asking first and doing nothing among the choices. The balance is a
number: the situation shows its spread for each choice in the money view on Compare, and
commits no forecast of it. The decision is due in two days, as is one you describe about an
account with no day in your words.

**Sources.** Eight layouts. A statement in OFX or QFX: its lines (`money/ofx_statement`)
and its ledger balance (`money/ofx_balance`); the account is its ACCTID. A bank's CSV
download: its lines (`money/csv_statement`) and its balance history, one closing balance a
row (`money/csv_balances`). The bank's alerts download, read twice: its low-balance
warnings (`money/alerts_low`) and the alert set at your floor (`money/alerts_floor`). A
provider's payment history (`money/csv_payments`) and its renewal notices
(`money/csv_renewals`). In each CSV, the Account or Contract column holds the entity's id
in the app. A question settles only once every source is read past its due date, so the
bank's downloads are best added under one source name.

**Reference data.** `reference/emergency_savings.yaml`: 55% of US adults had emergency
savings that would cover three months of expenses in October 2024 (Federal Reserve,
Survey of Household Economics and Decisionmaking), so 45% did not. It is the starting
chance of "yes" for "under the floor in 90 days": a share of people under the floor at
one time standing in for the chance of going under it, weak until your own accounts
settle. `reference/rent_caps.yaml`, a rule table: the most a covered rent may rise in a
year, 5% plus the change in the cost of living and 10% at most in California (Civil Code
§1947.12), 7% plus it and 10% at most in Washington (RCW 59.18.700). It is where a lease's
stated ceiling comes from. Both are grounded as assumed and pinned by version, and
replaced when your own history beats them in a backtest.

**Intake.** For an account: one recent month first, in your words; where its statements
come from; its floor; the bank's low-balance alert. For a contract: its last renewal
first, in your words; when it next renews; its ceiling; where its payment history is.
Answers make drafts only.

**Fixtures.** An invented household: an everyday account with twelve month-end balances
from March 2025 to February 2026, low-balance warnings and one floor alert; a joint
account opened in February; and five contracts, four bills with eleven past renewals
between them, and a lease. The seeded run cuts the everyday account back twelve times
over. Every name, account number, amount and date is made up.

**Left out.** Investments and their returns; loans, interest and fees; taxes; transfers
between your own accounts as one movement; accounts in currencies other than US dollars,
whose number questions void; a fit for each account or each contract; why money moves;
a contract's charges between renewals in a run; asking reaching anyone in a run; and live
bank connections, which are package 6.1's.
