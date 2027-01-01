# Draft PR description (local)

## Summary

Prepare Spoolstep v0.3.0-rc.1 with reusable typed sessions, portable replay, browser comparison, a standalone shipping-rule consumer, a bounded suite runner and a native DAP adapter with an installable local VS Code extension. Preserve the original language, dependency-free native core, CLI behavior and v1 replay identifiers.

## Demonstration

The original and flipped intervals programs emit the same transcript and return 9 while storing to different heap destinations. The synthetic shipping rule independently records its first wrong threshold decision at step 10, line 6, PC 9. Consumer, CI, browser and editor validate the same recipe and distinguish the result from the expected host decision.

## Qualification

The local reports and one-command entry point are linked from `docs/engineering/phase-3.md`. The handoff separates tested native, browser and editor platforms from unavailable toolchains or launch failures. The release candidate is uncommitted and unpublished. Remote review and publication require separate approval.

## Rollback

Apply the validated reversible patch backwards to the exact recorded starting tree or reinstall the verified v0.2.0 artifact into an isolated root. Preserve the two prior phase patches and existing release archives. Uninstall the local VSIX from its isolated profile if needed.
