## Changes in 0.2.0

Export step timing, change classifications and untested steps for review.

Filter the `change` column in `steps.csv` to separate gradual changes, jumps and untested steps. Blank estimates mean the step could not be evaluated. Delays are in seconds.

Reports now include section links and a responsive layout. The installers recognise Apple Silicon under Rosetta and Windows on ARM under emulation.

## Download

| System | File |
| --- | --- |
| Windows (Intel/AMD) | `stepdrift-windows-x64.exe` |
| Windows (ARM) | `stepdrift-windows-arm64.exe` |
| macOS (Apple Silicon) | `stepdrift-macos-arm64.tar.gz` |
| macOS (Intel) | `stepdrift-macos-x64.tar.gz` |
| Linux (Intel/AMD, any distribution) | `stepdrift-linux-x64.tar.gz` |
| Linux (ARM 64-bit, any distribution) | `stepdrift-linux-arm64.tar.gz` |
| Linux (ARM 32-bit, e.g. older Raspberry Pi and gateways) | `stepdrift-linux-armv7.tar.gz` |

`SHA256SUMS` lists the checksum of every file. Each file also carries a build
provenance attestation: `gh attestation verify <file> --repo yunusemrejr/stepdrift`.

Install and first steps: see the [README](https://github.com/yunusemrejr/stepdrift#readme).
