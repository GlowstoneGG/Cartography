# Conformance files

Every implementation of `SPEC.md` runs these.

- `valid/<name>.carto` MUST decode to `valid/<name>.json`. In the JSON, every container is
  unpacked to one table index per entry, heightmaps to 256 values, light to `none`, `zero`,
  `full` or the 2048 bytes in hex, and user data and NBT to hex.
- The uncompressed files (`minimal`, `mixed-uncompressed`) MUST be written back byte for byte from
  what was read. zlib output differs between libraries, so `mixed` is only read.
- Every `invalid/<name>.carto` MUST be refused. The name says why.

The Rust crate generates them: `cargo test --test vectors -- --ignored generate` in `rust/`.
Change them only with the spec.
