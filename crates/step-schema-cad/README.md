# step-schema-cad

CAD application protocol wire metadata generated from authoritative EXPRESS
schema inputs at build time. The compiler is a build dependency; consumers
only need the generic Part 21 runtime and generated static metadata.

Use a specific edition when known. CAD_WIRE supports structural queries
across the included editions when their matching wire layouts agree.
Attribute constants identify the original declaring entity and attribute
name, rather than a potentially edition-specific flattened ordinal.

This crate does not validate EXPRESS domains, subtype constraints, or
reference integrity. It borrows original authored parameters; CAD-specific
unit and geometry interpretation belongs to the consumer.

The source assets and their provenance are in [schemas](../../schemas/README.md).
