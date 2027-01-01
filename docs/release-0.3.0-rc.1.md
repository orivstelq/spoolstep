# Spoolstep 0.3.0-rc.1 local release candidate

This version is prepared for local qualification. The published v0.2.0 release and its original archive instructions remain available unchanged. The bytecode language, checked signed 64-bit values, deterministic tapes, source compiler and zero-dependency core are preserved. Portable schema, VM semantics and compiler identifiers remain v1.

## Candidate features

- Reusable debugger sessions with typed stops, cancellable instruction slices, source visits, function-scoped watches, retained undo/checkpoints and last-store coordinates.
- Versioned portable failure recipes with SHA-256 state fingerprints and explicit full or redacted exports.
- Static browser debugger with a WebAssembly worker, paged state views, local import/export, offline shell and write-occurrence comparison. The synthetic intervals demo demonstrates matching output and different heap destinations.
- Standalone packaged Rust shipping-rule consumer and bounded machine-readable suite runner, with an explicit artifact policy and provider-neutral CI handoff.
- Local Debug Adapter Protocol executable and platform-specific VS Code extension with source and instruction navigation, recursive frames, read-only evaluation, data watches and replay launch.

Local build instructions are in the [README](../README.md). The [engineering handoff](engineering/phase-3.md) records the final test matrix, native/browser measurements, reproducible artifacts and A/B clean-build results. Local qualification does not establish independent adoption, cross-platform support beyond tested hosts or marketplace availability.

## Release and rollback

The candidate has an explicit pre-release version to avoid confusing it with the existing v0.2.0 package. Use separate artifact and installation roots. To roll back the native executable, install the verified v0.2.0 source package or archive into an isolated installation root and check `spoolstep --version` plus the triangular and intervals examples. Keep the earlier candidate and replay artifacts for inspection. Portable v1 recipes require an implementation supporting their schema and semantics identifiers, so the v0.2.0 CLI cannot validate v1 JSON recipes.

Before publication, obtain explicit approval for each remote action and the distribution targets. Confirm release checksums, platform availability, minimum supported Rust qualification and third-party notices. Hosted usage, marketplace publication and external adoption remain separate from these local results.
