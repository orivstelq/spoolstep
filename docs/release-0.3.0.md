# Spoolstep 0.3.0 release qualification

This release branch builds on the Phase 1–3 candidate. The [Phase 3 candidate handoff](engineering/phase-3.md) records the initial local results. The [candidate notes](release-0.3.0-rc.1.md) describe the features. Portable replay, VM and compiler identifiers remain v1.

## Native and browser qualification

The 0.3.0 branch retains the audited v0.2.0 base and all 127 candidate files. Native Apple silicon qualification on Rust 1.100.1 passed 44 debug tests, 44 release tests, 40 core-only tests, strict Clippy, formatting, documentation and release build. The separately packaged application and suite runner exported identical synthetic replay bytes. The independent CLI verified the state at step 10, line 6, PC 9, where the deliberately faulty threshold wrote 0 instead of 1. Browser and actual VS Code 1.151.1 extension-host checks reopened that same file. The protocol suite passed seven tests. The extension was installed twice in an isolated profile and its installed adapter bytes matched the VSIX.

Chromium 160.0.8195.19 and WebKit 27.2 passed the production workflows. Cached Playwright Firefox 162.0 fails before navigation while locating its temporary profile. The test now reports a failure. The free standard-runner matrix exercises all three automation browsers and separately tests unmodified stable Firefox 162.0.2 using WebDriver. Native Linux and Rust 1.85 are binding gates requiring actual execution.

## Reproducibility

External Cargo path-package identity contributed to the differing adapter binaries in the initial rehearsal. The release build stages the unchanged package sources with a common temporary workspace and remaps the two build and Cargo source paths. The existing isolated manifests and dependency lock remain authoritative. Run:

```sh
python3 ci/repro-adapters.py /path/to/new-build-directory
```

Two independent macOS ARM64 builds matched the DAP SHA-256 `bc2067756acab64c94221570f0c5f7aa27b89939bdc0cc3e0664609b47211c54` and suite SHA-256 `5596156406808aaf882be4fa47cea62806ec3f4d82d6cfef43f17a1d33abedbc`. This check fails on binary drift. The clean packaging rehearsal also fails when output manifests differ. Native Linux qualification is still required.

## Release decision

Publication is held until every binding gate passes on the exact final source. The repository has no configured GitHub Pages site. Enabling a publishing source requires a separate repository-settings authorization. No tag or release exists for 0.3.0, and no deployment has taken place.

Use the [editor guide](editor.md), [consumer walkthrough](../consumer/README.md), [replay reference](replay-recipe.md), and [benchmark method](benchmark-method.md) for local reproduction. Roll back the native executable to the verified v0.2.0 archive in a separate installation directory, and keep the replay files for inspection. The prior release cannot validate v1 JSON recipes.
