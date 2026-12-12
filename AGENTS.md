# Repository Guidelines

## Repository Guidance

This file, the in-tree README, and the test suite provide the complete
repository-local development guidance. Plain Git checkouts and Cargo Git
dependencies require no external agent-instruction submodules.

## What This Crate Is, And Is Not

`step-p21` implements **ISO 10303-21**: the clear-text encoding of the exchange
structure, i.e. the syntax of a `.step` file. It tokenizes, parses and serializes
that syntax, and hydrates entity tables through the `Holder` machinery.

It does **not** own the *vocabulary*. What `PLANE`, `ADVANCED_FACE` or
`MANIFOLD_SOLID_BREP` mean is Part 42/43, the AICs and the application protocols
(AP203, AP214, AP242) -- a consumer's concern. Keep that boundary: entity
semantics belong in the consumer, not here.

`step-p11` and `step-p11-derive` are the EXPRESS (Part 11) schema compiler. They are
retained because this workspace's own tests use `step_p11_derive::inline_express!` to
exercise the `Holder`/table machinery, and they are **not published**.

## Build, Test, and Development Commands

```bash
# Run everything (this also builds everything).
cargo test --workspace

# One crate.
cargo test -p step-p21

# Format and lint before committing.
cargo fmt --all
cargo clippy --workspace --all-targets
```

`crates/step-p11/tests/snapshots/` and
`crates/step-p21-derive/src/snapshots/` contain generated-code snapshots.
Review actual source diffs before accepting changes. Application-protocol schema
sources are retained under `schemas/`; do not commit unused generated Rust AP
modules, which are not part of the published runtime API.

## Naming

Public names are spelled out. Prefer the full word over an abbreviation a reader
has to decode: `parameter` not `param`, `reference` not `ref`, `identifier` not
`id` where the long form is the domain term. This is deliberately different from
upstream, which inherited terse EXPRESS-flavored names.

Prefer a coherent API over carrying compatibility aliases. Document breaking
changes explicitly and update downstream consumers together.

Standard-mandated spellings are not ours to change: `ISO-10303-21`, entity
keywords (`ADVANCED_FACE`), and EXPRESS keywords stay exactly as the standard
writes them, including case.

## Tests

A test's name states the invariant, not the mechanics. Prefer inputs taken from
real exchange files over synthetic ones, and say in a comment where the shape
came from -- a regression row is only convincing if the reader can see why that
input matters.

Two behaviors are load-bearing for downstream users and must never regress:
`''` as an escaped apostrophe, and `()` as an empty aggregate. See
`crates/step-p21/tests/unreleased_syntax_fixes.rs`.

## Upstream

This is a fork of [`ricosjp/ruststep`](https://github.com/ricosjp/ruststep)
(Apache-2.0). Keep the LICENSE and the upstream copyright, and record divergence
in `CHANGELOG.md` -- Apache-2.0 requires stating changes. Fixes that are not
fork-specific are worth offering upstream.
