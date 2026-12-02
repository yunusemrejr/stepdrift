# How stepdrift works

Credit: Yunus Emre Vurgun & Fable 5.2. Licence: MIT.

This page has three parts. Part 1 is for anyone, with no technical background.
Part 2 is the exact method. Part 3 lists the limits and the published work the
statistics come from.

---

## Part 1. The idea in plain words

### The problem

Many machines do the same small routine all day. A valve opens, an air
cylinder pushes out, a sensor says "I am at the end", a clamp closes, and the
routine starts again. One run of the routine is called a **cycle**.

Over weeks, one of those movements gets a little slower. A cylinder seal wears.
A filter clogs. A valve gets sticky. Nobody notices a tenth of a second. Then
the whole cycle is half a second longer, parts per hour fall, and eventually
the machine waits for a movement that never finishes and stops.

At that moment someone has to answer one question: **which movement is late?**
The usual way is to stand beside the machine with a laptop and watch the
signals. That does not find a slowdown that took three months to build up.

### What the machine already records

Most machines already keep a log of their on/off signals: "Clamp_Closed went to
1 at 06:00:03.412". A change of a signal from off to on is a **rising
transition** (written `Clamp_Closed+`). From on to off is a **falling
transition** (`Clamp_Closed-`). The log is a long list of transitions with
times. That list is all `stepdrift` needs.

### What `stepdrift` does with it, in five steps

1. **Finds where a cycle starts.** It looks for the transition that happens
   about once per cycle and most regularly, and calls it the **anchor**. You can
   also name it yourself.
2. **Learns the normal order.** Cutting the log at every anchor gives hundreds
   of cycles. The ordering that most of them share is the normal sequence (the
   **template**). A cycle that has a different order, or a missing or extra
   transition, is listed separately as **irregular**.
3. **Learns who waits for whom.** For each transition it asks: which earlier
   transition is it always a steady time behind? That earlier one is its
   **driver**. "Cylinder extended" is always about 0.8 s behind "cylinder
   extend command". The pair (driver, transition) is one **step** of the
   machine, with a typical delay and a normal spread. Nobody had to type in
   the wiring diagram: the timing of the log gives it away.
4. **Checks every step for slow change.** For each step it asks whether the
   delay is trending upward over the cycles, whether it jumped at some point,
   and by how much. It uses tests that ignore the odd freak value.
5. **Adds it up.** If the cycle got 0.4 s longer, how much of that is the
   cylinder, how much is the vacuum, and how much is not explained? The parts
   must add up to the total, and the unexplained rest is printed, not hidden.

If the log ends in the middle of a cycle and the machine has been waiting longer
than usual, `stepdrift` says which transition it is waiting for, which earlier
transition that waits on, how long that normally takes, and how long it has been
waiting so far.

### Why this is useful

- It points to **one movement** instead of "the machine is slow".
- It finds a slowdown **before** the machine stops, while it is still cheap to
  fix (a seal, a filter, an air line).
- It tells a **sudden** change (something was replaced or adjusted on a certain
  day) from a **gradual** one (wear), and gives the cycle number, so you can
  look up what happened that day.
- It needs **no wiring knowledge, no PLC program and no plant network**: a
  log file you already have is enough.
- It never writes to a machine and never sends anything out.

### A picture of one cycle

```
Clamp_Cmd+      ──┐
                  │ 0.60 s
Clamp_Closed+     └──▶ (sensor says the clamp is shut)

CylB_Extend_Cmd+ ─┐
                  │ 0.80 s when new, 1.15 s now
CylB_Extended+    └──▶ (sensor says the cylinder is out)   <-- slower
```

Each arrow is one step. `stepdrift` measures the length of every arrow in every
cycle and watches how the lengths change.

### How to read the answer honestly

`stepdrift` reports what the log shows: "this step's delay grew from 0.86 s to
1.09 s over the log, and the trend is very unlikely to be chance". It does not
know why. It says which step to look at first. A cylinder that slows can mean a
worn seal, low air pressure, a sticky valve or a changed load; the log cannot
tell these apart. When the log has too few cycles to judge, the tool says so
instead of guessing.

### Words used in this repository

| Word | Meaning |
|---|---|
| signal | one on/off wire or tag, such as `Vacuum_On` |
| transition | a signal changing: `Vacuum_On+` (off to on) or `Vacuum_On-` |
| cycle | one run of the routine, from one anchor to the next |
| anchor | the transition that starts a cycle |
| template | the normal order of transitions within a cycle |
| driver | the earlier transition that a transition waits on |
| step | a driver and the transition that follows it, with a typical delay |
| median | the middle value when numbers are sorted; one freak value cannot move it |
| MAD | median absolute deviation: the middle size of the gaps from the median; a spread measure that ignores freak values |
| drift | a delay that moves steadily or jumps over the cycles |

---

## Part 2. The exact method

### Input

Two file shapes are read; the tool detects which one it has.

- **Event log**: one row per change with a timestamp, a signal name and a value
  (`0`/`1`, `TRUE`/`FALSE`, `ON`/`OFF`).
- **Sampled trace**: one row per sample with a timestamp and one 0/1 column per
  signal.

Both become a time-ordered list of transitions. The first value seen for a
signal sets its starting state and produces no transition. A repeated value
(`1` after `1`) is not a transition, but its timestamp still extends the end of
the log: that end is used to judge how long a stalled machine has been waiting.
Rows with the same timestamp keep their file order.

### 1. Anchor

For each transition type (signal and direction) count its occurrences and
measure the gaps between consecutive occurrences. A type is a **candidate** when
it occurs at least 3 times and its count is within 20 % of the median count over
all types (so it occurs about once per cycle). Among candidates, the anchor is
the one with the smallest **coefficient of variation** of its gap (standard
deviation of the gaps divided by their mean), because the most regular
transition is the best clock. Ties go to the type seen first in the log. The
chosen anchor and the runners-up are reported. `--anchor "<Signal+>"` overrides
the choice. The log is cut at every anchor occurrence; transitions before the
first anchor belong to no cycle.

### 2. Normal sequence

Every cycle has an ordering: the list of its transition types in time order. The
most frequent ordering is the template (ties: the one seen first). The last
cycle does not vote when there are three or more cycles, because the log can
end inside it. Each cycle is then:

- **regular**: its ordering equals the template;
- **incomplete**: the last cycle, and its ordering is a strict beginning of the
  template (this is where a stall is diagnosed);
- **irregular**: anything else. The report lists what is missing, what is extra
  and whether the order changed.

Only regular cycles are used for timing, so one skipped transition does not
corrupt every measurement. The template can have at most 64 transitions.

### 3. Timing diagram

Take the regular cycles. For each template transition B after the anchor and
each earlier transition A in the template, compute the delay `t(B) - t(A)` in
every cycle. The **driver** of B is the A whose delay changes least from one
cycle to the next: the rank of A is the MAD of the differences between the
delays of consecutive cycles. A delay that drifts steadily or jumps once has
small consecutive differences, so a step that is slowing down still finds its
true driver. (Ranking by the plain MAD of the delay would punish exactly the
step that is drifting, and an anchor with a constant offset would win.) If two
candidates rank equally, the nearest A in time wins. The step A to B has the
median delay as its typical value and the plain MAD of the delay as its spread.

A floor on both numbers is used so that logs with coarse timestamps (a sample
period, whole seconds) do not produce a spread of exactly zero. The floor is the
timestamp resolution: the coarsest step among 1, 0.1, 0.01, 0.001 and 0.0001 s
of which every timestamp in the file is a multiple (0.0001 s when none fits).
For a sampled trace the floor is at least the median gap between rows.

### 4. Drift of each step

Each step gives one delay per regular cycle: a series `y[0..n)`. The tool needs
at least 30 regular cycles (`min_cycles`, default 30) and never fewer than 9.

- **Trend size**: the Theil-Sen slope, the median of the slopes between all
  pairs of points. One wild value cannot tilt it.
- **Significance**: the Mann-Kendall test. It counts, over all pairs, how often
  a later value is higher than an earlier one, and compares that count with what
  chance would give (normal approximation with a tie correction). The p-value is
  two-sided.
- **Change point**: the CUSUM position. Subtract the mean from each value and
  add them up as you go; the cycle where the running total is farthest from zero
  is where the level changed (Page 1954). It splits the series into "before" and
  "after" and gives the median of each.
- **Early against late**: the median of the first third of the cycles against
  the median of the last third, and the change expressed in MADs of the first
  third.
- **Shape**: *abrupt* when two flat levels (before and after the change point)
  fit the data with less total absolute error than the Theil-Sen line does,
  otherwise *gradual*. A gradual trend has a CUSUM peak near its middle; that
  is not a sudden event and the report says so.

A step is **slower** when the p-value is below 0.01 **and** the early-to-late
change is upward and larger than 3 MADs of the early cycles. A change that
passes the same test downward is reported as **faster** in a separate list.
With very long logs (above 2000 regular cycles) the trend and Mann-Kendall
computations use 2000 evenly spaced cycles, because their cost grows with the
square of the length; the thirds, the medians and the CUSUM use all cycles.

### 5. Reconciliation

The **sequence time** of a cycle is the time from the anchor to the last
transition of the template. Follow the drivers backwards from the last
transition to the anchor: this chain of steps adds up, cycle by cycle, to exactly
the sequence time, so the chain shows which steps can make the cycle longer.

For the sequence time and for every step on the chain, take the median of the
last third of the cycles minus the median of the first third. Then:

- `total change` is the change of the sequence time;
- `explained` is the sum of the changes of the chain steps reported as slower;
- `remainder = total change - explained`. It is split into the change of chain
  steps that were not flagged and a small gap that exists because medians do
  not add exactly.

The three parts always add up to the total. A slower step that is not on the
chain is listed but explains nothing: it does not lengthen the cycle. The report
also gives the period (time from anchor to anchor); when the period stays flat
while the sequence time grows, the machine is using up slack, not yet losing
output.

### 6. Stall

If the last cycle is incomplete, the next expected transition is the template
entry after the last one seen. Its driver, typical delay and limit come from step
3. The unfinished cycle is replayed through the C watcher (below) and the watcher
decides whether the wait is a stall; the numbers it reports are the numbers shown.
The log has been waiting for `log end - t(driver)`. The finding is stated as a
stall when that exceeds the limit `median + 6 MAD`; otherwise the report says the
log ends too soon to judge. The same limit is used to list completed cycles in
which a step took longer than `median + 6 MAD` (the highest-scoring ones, with
the full count per step).

### The C core (what a gateway could run)

`core/stepdrift_core.c` is a watcher of about 200 lines of C99 with no memory
allocation and no dependencies. You give it the learned template (each step's
transition id, driver, typical delay and tolerance), then feed transitions one
at a time. It answers with events: `LATE`, `MISSING`, `OUT_OF_ORDER`, `EXTRA`,
`STALLED` and `CYCLE_DONE`. Its whole state is one struct of about 1 KB. The
analysis tool uses the same watcher to diagnose the stall, so the report and a
gateway running the core agree.

### Parameters and defaults

| Parameter | Default | Meaning |
|---|---|---|
| anchor count tolerance | 20 % | candidates occur about once per cycle |
| minimum regular cycles | 30 | below this, no drift verdict |
| significance level | 0.01 | Mann-Kendall p-value limit |
| effect size | 3 MAD | early-to-late change must exceed this |
| long step | median + 6 MAD | stall and long-step limit |
| MAD floor | timestamp resolution | prevents a zero spread on coarse data |

### What the program writes

`stepdrift demo` writes the sample file `stepdrift-demo.csv` (seeded, so it is
the same file every time) and analyses it. For any file, the program prints the
verdict and one line per finding, writes the HTML report next to the input as
`<input-stem>.stepdrift.html` (or to `--out`) and opens it. `--json` prints the
full result, including the parameters used, and nothing else. The exit code is
0 when the run found nothing to act on, 1 when it found a slower step, an
irregular cycle or a stall, and 2 when it could not run.

---

## Part 3. Limits and sources

- **Correlation is not a cause.** A slower step is where to look first, not a
  diagnosis.
- **Serial correlation.** Delays of neighbouring cycles are not always
  independent (warm-up, shift changes). Mann-Kendall then reports small p-values
  too easily. The 3 MAD size rule limits false alarms from this, but a slow
  oscillation (daily temperature) can still look like a trend; look at the plot.
- **The driver is the earlier transition with the steadiest delay**, which is usually the
  physical cause but not always. Two transitions that always follow one command
  together can swap. The report shows the chosen driver; check it against the
  drawing if the answer matters.
- **A step whose delay flips between two levels every few cycles** (two
  recipes, a part that alternates) is unsteady even by the consecutive-cycle
  rule, and a steadier but unrelated earlier transition can win as driver. A
  smooth drift or one jump does not cause this. Use `--anchor` and the plot to
  confirm.
- **Parallel movements.** When a step waits for the later of two movements, its
  delay measured from either one is unsteady and the learned driver may be
  imperfect.
- **Timestamps** must be in the same clock for all signals. A log whose clocks
  differ by seconds gives nonsense delays.
- **Resolution.** If the log only records seconds, delays shorter than a second
  cannot be resolved.
- **Several machines or recipes in one log** produce several templates; the tool
  uses the most frequent and lists the others as irregular.
- **Little data.** Under 30 regular cycles there is no drift verdict. Under 9
  there is none at all.

### Published methods used

- Theil, H. (1950). A rank-invariant method of linear and polynomial regression
  analysis. *Proceedings of the Koninklijke Nederlandse Akademie van
  Wetenschappen* 53.
- Sen, P. K. (1968). Estimates of the regression coefficient based on Kendall's
  tau. *Journal of the American Statistical Association* 63.
- Mann, H. B. (1945). Nonparametric tests against trend. *Econometrica* 13.
- Kendall, M. G. (1975). *Rank Correlation Methods*, 4th ed. Griffin.
- Page, E. S. (1954). Continuous inspection schemes. *Biometrika* 41.
- Hampel, F. R. (1974). The influence curve and its role in robust estimation.
  *Journal of the American Statistical Association* 69 (median and MAD).
