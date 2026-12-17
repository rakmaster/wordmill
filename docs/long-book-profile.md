# Long manuscript profile

Measured December 16, 2026 on an Apple M2 Pro with 16 GiB RAM, macOS 26.6.2,
Rust 1.99.1, Wordmill base `8c14a9d` and Cargo’s release profile.

## Reproduce

```sh
fixture_dir=$(mktemp -d)
python3 scripts/long-book-fixture.py "$fixture_dir/jane.novel"
cargo build --locked --release
WORDMILL_LONG_BOOK="$fixture_dir/jane.novel" cargo test --release --locked --bin Wordmill profile_long_manuscript -- --ignored --nocapture
```

The repository generator uses Project Gutenberg #1260, Jane Eyre. This run used
curl for the generator’s HTTPS downloads because local Python rejected the
certificate chain. The resulting JSON contained 185,262 whitespace-separated
words, 40 sections and four portraits. Its SHA-256 was
`b9279fae37737bbd1e9fbda8cde330520bd5979f0ac2392e23157a33f1c02ed5`.
Upstream text and images can change.

## Idle

Open Chapter XXVII in the native release app and leave the editor alone
without placing a caret. For this run a copy had that chapter moved to the
first position before opening. After startup settled, sample cumulative
process CPU time with `ps -p PID -o time=` every 10 seconds for 30 seconds.
All four readings were 14.30 CPU seconds. At 0.01 s resolution there was
no measurable increase. This covers only the idle state tested. A blinking
caret, open popup or active background work can cause redraws.

## Timings

Each row gives milliseconds for 100 observations after 10 warmups in the
first run. Results are machine-specific. The harness uses egui without GPU
presentation or OS input scheduling. Typing measures the Edit tab processing
one inserted character at 1280 × 820 with vi, spelling and grammar disabled.
It verifies all 110 insertions. Projection and layout are separate probes,
so their times should not be added to the editor frame. The layout probe
appends a character for each sample and uses 18 point text at 680 points wide.

| Operation | Median (ms) | 95th percentile (ms) |
|---|---:|---:|
| XXVI (4,227 words) projection | 0.101 | 0.105 |
| XXVI changed layout | 0.130 | 0.137 |
| XXVI unchanged editor frame | 0.369 | 0.372 |
| XXVI typing frame | 0.581 | 0.589 |
| XXVII (11,065 words) projection | 0.217 | 0.219 |
| XXVII changed layout | 0.170 | 0.182 |
| XXVII unchanged editor frame | 0.806 | 0.809 |
| XXVII typing frame | 1.213 | 1.237 |
| History comparison hash | 0.288 | 0.292 |
| Audio cache hit including hash | 0.289 | 0.291 |
| Format key | 0.284 | 0.288 |
| Writing log update, 0 sections changed | 0.063 | 0.063 |
| Writing log update, 1 section changed | 0.123 | 0.124 |
| Writing log update, 40 sections changed | 12.610 | 13.398 |
| Goals panel, 0 sections changed | 2.222 | 2.247 |
| Goals panel, 1 section changed | 2.286 | 2.300 |
| Goals panel, 40 sections changed | 14.772 | 15.242 |

The cache probes exclude rebuilding content. Goals has a 200,000-word target
and logging enabled. The baseline starts after the typing probes. Each changed
section receives a short addition, then the panel repeatedly renders without
further edits. The one-section case changes the preface. The 40-section case
is a stress test for widespread revision.

## Recommendation

A second run put median typing at 0.604 and 1.257 ms and each cache probe
below 0.30 ms. Leave those paths alone for now. The Goals panel took
2.368 ms with one change and 15.348 ms with all sections changed on the
repeat run. The writing log alone took 13.069 ms in the latter case.

That leaves little of a 16.67 ms frame at 60 Hz for the rest of the UI.
This is a risk of stutter while interacting with Goals after extensive
revision. These measurements do not establish dropped frames in the native
app. The first follow-up worth testing is to reuse the last per-section
word differences while both the section text and daily baseline are
unchanged. Verify undo, deletion, day rollover and log toggles, then rerun
these cases to check both latency and counting accuracy before shipping it.
