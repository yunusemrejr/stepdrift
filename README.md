# stepdrift

stepdrift reads the on/off signals of a machine, learns how long each step of its cycle normally takes, and shows which step has become slower.

In technical terms: per-step cycle time analysis of a PLC sequence from logged digital I/O, with drift detection and the transition condition a stalled step is waiting for.

## The problem, explained simply

Suppose you leave home ten minutes later than you did a year ago and cannot say why. Somewhere between the alarm clock and the front door a step has grown longer, a little each week, and no single morning felt different. A machine has the same problem. It repeats one sequence all day (clamp closes, cylinder goes out, part is welded, cylinder comes back), and a worn valve or a sticking cylinder adds a tenth of a second to one step. Nobody sees a tenth of a second, yet over a shift it becomes hundreds of parts that were never made, and one day the step takes so long that the machine stops with a timeout. stepdrift reads a recording of those signals, works out the sequence by itself, and names the step that is slowing down long before the machine stops.

## What you get

![The stepdrift report for the demo file](docs/report.png)

A single HTML page, readable offline, with the answer first.

- The red or amber band at the top is the verdict in one sentence: how many steps slowed, by how much, and whether the log ends with the machine waiting for something.
- Each numbered finding names one movement ("From CylB_Extend_Cmd+ to CylB_Extended+ is 0.23 s slower") and draws the delay of every cycle, so you can see whether it crept up like wear or jumped on one day like a change.
- One finding adds the parts up: how much longer the whole sequence takes now, and how much of that the slowed steps account for.
- At the bottom are the table of every step, the cycles that did not follow the normal sequence, and a glossary of the words used.

## Try it in one minute

| System | How |
| --- | --- |
| Windows | Download the `.exe` from the [Releases page](https://github.com/yunusemrejr/stepdrift/releases/latest) and double-click it. |
| macOS and Linux | `curl -fsSL https://raw.githubusercontent.com/yunusemrejr/stepdrift/main/install.sh \| sh` |
| Windows, from a terminal | `irm https://raw.githubusercontent.com/yunusemrejr/stepdrift/main/install.ps1 \| iex` |

Then run:

```
stepdrift demo
```

The program writes `stepdrift-demo.csv` into the current folder, analyses it, and opens the report. The file is a made-up packaging cell with 8 signals (a conveyor, a part sensor, a clamp, two cylinders and a vacuum gripper), 600 cycles of about 12 seconds each and 9,598 rows. The answer is planted in it, and stepdrift should find all of it:

- the cylinder B step slows down smoothly from 0.80 s to 1.15 s over the 600 cycles,
- the vacuum step jumps by 0.12 s at cycle 400 and stays there,
- four cycles lack the vacuum confirmation,
- the recording ends with the machine waiting for cylinder B to report that it is out.

The terminal prints this:

```
Two steps have slowed and the sequence now takes 0.33 s longer (8.22 s to 8.55 s). 4 cycles did not follow the normal sequence. The log ends waiting for CylB_Extended+, which normally follows CylB_Extend_Cmd+ by 0.98 s.
  CylB_Extend_Cmd+ to CylB_Extended+: +0.23 s (0.86 s to 1.09 s), gradual
  Vacuum_On+ to Vacuum_OK+: +0.12 s (0.50 s to 0.62 s), abrupt, at cycle 401
  Waiting for CylB_Extended+ for 25.41 s (it follows CylB_Extend_Cmd+ and normally takes 0.98 s, limit 1.51 s).
  Cycle 58: Vacuum_OK+ and Vacuum_OK- did not happen
  Cycle 152: Vacuum_OK+ and Vacuum_OK- did not happen
  Cycle 234: Vacuum_OK+ and Vacuum_OK- did not happen
  Cycle 479: Vacuum_OK+ and Vacuum_OK- did not happen
```

The analysis takes under a second. Cylinder B shows +0.23 s and not the planted 0.35 s because stepdrift compares the typical delay in the first third of the recording with the typical delay in the last third, and a smooth slope is still rising at both ends. Cycles are counted from 1.

## Use it on your own data

stepdrift needs a recording of the machine's digital signals with a time stamp on every row. Export it from your PLC trace, your historian or your SCADA as a CSV file. Two layouts are understood, and stepdrift recognises which one it has been given.

**An event log**, one row each time a signal changes:

```
timestamp,signal,value
2026-03-02 06:00:13.745,Clamp_Cmd,1
2026-03-02 06:00:14.021,CylB_Extend_Cmd,1
2026-03-02 06:00:14.462,Clamp_Closed,1
2026-03-02 06:00:14.813,CylB_Extended,1
```

The value may be `0` and `1`, `TRUE` and `FALSE`, or `ON` and `OFF`. The time may be a date and clock time, as above, or a Unix time such as `1772427600`.

**A sampled trace**, one row per scan, with a time column and one 0/1 column for every signal:

```
time,Clamp_Cmd,Clamp_Closed,CylB_Extended
0.00,0,0,0
0.02,1,0,0
0.04,1,0,0
```

A time column named `time` or `timestamp` may also hold plain numbers, which are read as seconds since the start of the recording. The report says so in its notes.

Then run it on the file, or drag the file onto the program:

```
stepdrift line3-events.csv
```

The report is written next to the input as `line3-events.stepdrift.html` and opened in the browser. Run `stepdrift` with no arguments and it asks you to drag a file onto its window and press Enter, or to type `demo`.

| Option | What it does |
| --- | --- |
| `--anchor "Clamp_Cmd+"` | Names the transition that starts a cycle. `+` is a signal turning on, `-` turning off. Left out, stepdrift picks the steadiest one. |
| `--out report.html` | Writes the report there instead of next to the input. |
| `--json` | Prints the result as JSON and nothing else, for scripts. |
| `--no-open` | Does not open the browser. This is also the case when the output is not a terminal. |

The exit code tells a script what happened: 0 means it ran and there is nothing to act on, 1 means it ran and found something, 2 means it could not run (a missing file, a file it cannot read, an unknown anchor).

How much data is enough? At least 30 regular cycles. With fewer, stepdrift says that it cannot judge and does not guess.

## How to read the result

- **The verdict band.** Red means the log ends with the machine waiting for a transition that is long overdue. Amber means a step slowed or cycles broke the sequence. A normal verdict says that nothing needs action.
- **"Waiting for ..."** The last cycle in the log never finished. stepdrift names the transition it was waiting for, the earlier transition it normally follows, how long that normally takes and how long the machine has waited. Start with the output and the sensor of that movement. The log cannot say whether the sensor, the actuator or the air or hydraulic supply is at fault.
- **"From A to B is 0.23 s slower."** Transition B normally follows transition A (A is the "driver" of B). The chart plots that delay for every cycle. A line that rises slowly is the pattern of wear: a seal, a filter, a sticking valve, a weak supply. A step in the line on one day is the pattern of an event: a part replaced, a setting changed. The cycle number of the step is in the finding, so you can ask what happened on that day.
- **"The sequence got 0.33 s longer."** The whole sequence is the time from the first transition of the cycle to the last. The bars show how much each slowed step added, so you can see whether the slowed steps are the whole story or whether other steps changed too.
- **"N cycles did not follow the normal sequence."** Cycles with a missing or extra transition are listed instead of measured, so one skipped transition cannot distort the timing. A transition that never happened can mean a sensor that did not switch, a wiring fault, or a machine that really skipped it. If the cycles cluster in one shift, look at what that shift did.
- **The normal cycle.** The last finding draws one typical cycle from the median delays, with the slowed steps marked. It is the machine as it normally behaves.

## How it works

1. The log is turned into transitions: a signal turning on is `Name+`, turning off is `Name-`.
2. One transition is chosen as the anchor that starts each cycle. It must occur about once per cycle (within 20 percent of the typical count) and repeat at the steadiest period.
3. The log is cut at the anchor into cycles. The ordering of transitions that most cycles share becomes the normal sequence.
4. For every step stepdrift looks for its driver: the earlier transition whose delay changes least from one cycle to the next. This is how it finds that the cylinder, not the clamp, is what a sensor waits for, without being told.
5. The delay of each step is tracked cycle by cycle. A Theil-Sen line gives the slope, a Mann-Kendall test asks whether the trend is real (p below 0.01), and a CUSUM test finds where the level jumped. A step counts as slowed only when it is both significant and bigger than 3 typical deviations, so a statistically real but tiny change is not reported.
6. The chain of drivers from the anchor to the last transition adds up to the sequence time, so the change of the whole sequence is split into the parts that caused it.
7. If the last cycle is unfinished, stepdrift replays it through a small C watcher that says whether the wait is already longer than six typical deviations beyond the normal delay.

The exact algorithm, its parameters and the published methods behind it are in [docs/how-it-works.md](docs/how-it-works.md).

## What it cannot do

- It sees only the signals in the file. A slower step names where to look; it does not name the broken part.
- It needs one repeating sequence. If the recording mixes products or recipes with different sequences, the most common order is taken as normal and the others are listed as irregular.
- It finds slow changes and level jumps. A single slow cycle does not enter the verdict; the report lists such cycles in a separate table. It does not predict when a step will reach a limit.
- The timing is only as good as the time stamps. A trace sampled every 0.1 s places each transition only to the nearest 0.1 s, so single delays are coarse, though a steady trend can still show over many cycles. Time stamps that jump because a clock was adjusted will look like a jump in timing.
- With fewer than 30 regular cycles it gives no verdict.
- Drivers are learned from the timing, not read from the PLC program. A coincidence of timing can name the wrong driver, which is why the report shows the delay chart so you can judge it.
- A machine that changes speed on purpose (a line speed change, a new recipe) will look like a jump.

## Can I trust it?

- It runs offline and sends nothing anywhere. It only reads the file you give it and writes the report and, for the demo, the sample file.
- It never writes to plant equipment. It has no way to connect to a controller.
- The same input gives the same result. The `--json` output is byte-for-byte identical between runs; the HTML report differs only in the "Generated" time.
- Release files carry SHA-256 checksums and build provenance.
- The code is small enough to read: a Rust application in `src/`, a C kernel in `core/` (the sequence watcher, no memory allocation) and C++ learning code in `ml/`.
- Tests include the demo with its planted answer (both slowed steps with the right drivers, the jump within 10 cycles of cycle 400, the four irregular cycles, the stall, no other step reported, the parts adding up to the total), bad inputs (empty, header only, wrong columns, binary and non-UTF-8 files, one row), a sampled trace, and a memory-safety run of the C and C++ code under AddressSanitizer and UndefinedBehaviorSanitizer.
- Not tested: real recordings from a plant. The planted answer proves the method works on data that behaves as described. Reports of wrong or missed results on your own data are welcome as issues, ideally with a small file that shows the problem.

The files are not code-signed. Windows SmartScreen shows "More info" and then "Run anyway". On macOS, a file downloaded through a browser may need `xattr -d com.apple.quarantine stepdrift` before it will start.

## Other tools that are close

- **PLC trace viewers** (the trace function in TIA Portal, TwinCAT Scope View and similar) record the signals and draw them. They show you the curves and leave the comparing across hundreds of cycles to you. stepdrift does that comparison and writes the answer.
- **Process mining libraries** such as [PM4Py](https://pm4py.fit.fraunhofer.de) learn the usual sequence of events from an event log. stepdrift uses the same idea for machine signals and adds the timing of each step, its drivers and a test for drift.
- **A spreadsheet or a data analysis script** can do all of this once you have worked out which signals to subtract from which. stepdrift is that work done once, for the common case of on/off signals.

## Build from source

You need Rust 1.82 or newer and a C and a C++ compiler.

```
git clone https://github.com/yunusemrejr/stepdrift
cd stepdrift
cargo build --release
```

The program is `target/release/stepdrift`. `cargo test` runs the tests, and `ci/sanitize.sh` runs the memory-safety check.

## The family

- [tripsleuth](https://github.com/yunusemrejr/tripsleuth): after a shutdown, shows which measurements went wrong first.
- [swingtune](https://github.com/yunusemrejr/swingtune): recommends how much detail a data archive can leave out for each signal.
- [fit2st](https://github.com/yunusemrejr/fit2st): learns a formula from past data and writes it as controller code.
- [cyclejitter](https://github.com/yunusemrejr/cyclejitter): checks from a network recording whether devices talk on time.
- [stopsift](https://github.com/yunusemrejr/stopsift): counts running time, cycles and short stops from one signal.
- [taggrammar](https://github.com/yunusemrejr/taggrammar): finds misspelt signal names and matches old names to new ones.
- [trialscout](https://github.com/yunusemrejr/trialscout): suggests the next machine settings to try.
- [tagtwins](https://github.com/yunusemrejr/tagtwins): finds differently named signals that show the same sensor.
- [clockmend](https://github.com/yunusemrejr/clockmend): puts two recordings with disagreeing clocks on one clock.

All ten share one small library, [plantbench](https://github.com/yunusemrejr/plantbench): the file reader, the numerics and the report pages.

## Licence and credits

MIT. Do what you want with it. Made by Yunus Emre Vurgun & Fable 5.2.
