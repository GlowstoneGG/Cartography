# cartography: rules for agents

The one set of rules for every coding agent (Claude, Codex, Gemini) and for people. `CLAUDE.md`
only imports this file.

## The spec is the authority

- `SPEC.md` defines the format. The Rust crate (`rust/`) and the Kotlin library (`kotlin/`)
  implement it. When code and spec disagree, the spec wins, or the spec changes first.
- A format change touches all of these in one change: `SPEC.md`, both implementations and
  `testdata/`. Regenerate the test files with
  `cd rust && cargo test --test vectors -- --ignored generate`; never edit them by hand.
- A change an older reader can't read bumps `VERSION` in the spec and both libraries. A new kind
  of data goes into a user data key first. Register the key in `SPEC.md`.

## Verify

Run both suites before finishing any change:

```sh
(cd rust && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
(cd kotlin && ./gradlew test)
```

## Untrusted input

A map file may come from anyone.

- Readers check every length, index, checksum and limit in the spec, and fail with the library's
  error type (`cartography::Error`, `CartographyException`). No panic, index exception or
  unchecked allocation on file data.
- Writers refuse anything a reader would refuse.
- Every bug fix comes with a test that fails without it. A new check on input comes with an
  invalid file in `testdata/invalid/` when both libraries can share it.

## Dependencies

- Rust: `flate2` and `crc32fast` only. Kotlin: the stdlib only; test-only dependencies are fine.
- No native libraries, in either language.
- No dependency on any server (Cinder, Minestom, Paper) in the core libraries. Loaders for a
  server go in their own module.

## Code

- Rust and Kotlin APIs stay in step: the same types, checks and error messages where they can.
- A comment says why, never what the code says. Cite the vanilla class a rule comes from
  (`SimpleBitStorage`, `PalettedContainer`).
- No `TODO` or `FIXME`. Mark a deliberate shortcut as `shortcut: <what is skipped>; <what the full
  version needs>`.

## Commits and pull requests

- No `Co-Authored-By` trailers, no "Generated with" lines and no other AI attribution, in commits,
  pull requests, issues or files.
- Publishing the crate or the Maven artifact, and tagging a release, are the owner's call. Don't
  do either unasked.
