# Contributing to Reva

Thanks for helping out.

## Ground rules

1. **Evidence contract is non-negotiable.** Every new analysis tool must return
   
ormalized_result, coverage and limitations. Never claim more than you
   observed.
2. **Keep OBSERVED / INFERRED / UNKNOWN separate.** An empty list only proves
   absence when coverage.status == "complete".
3. **No new hard dependencies on Ghidra/IDA/Hopper/JEB.** Those are optional
   providers behind feature flags.

## Setup

`ash
cargo build --release -p reva-cli
cargo test
cargo clippy --all
`

The desktop app lives in pps/desktop and needs the Tauri 2 prerequisites.

## Pull requests

- One concern per PR.
- Add tests for new parsers or format detectors (see ixtures/).
- Update the README's coverage table if you add a new format.

## Reporting bugs

Please use the issue template and attach a minimal sample (or the SHA-256 of the
binary — Reva can work from hashes for provenance checks).

---

Maintained by KabraxKing — [t.me/KabraxKing](https://t.me/KabraxKing)
