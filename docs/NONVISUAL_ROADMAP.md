# Nonvisual delivery plan

These are acceptance gates, not shipped features. The published series uses
three-part versions: 0.1.8 follows 0.1.7; 0.2.0 is a separate milestone, not
2.0.0. Keep the existing visual design for this work.

## 0.1.8: a dependable daily session

| Area | Evidence required before advertising support |
| --- | --- |
| Conversation | Capture a second turn after a tool-heavy first turn. Collapsed live and restored views contain only the query and reply. Expand each turn and compare ordered commands, errors, safe reasoning summaries and file events, including interrupted turns. Never synthesize missing historical events. |
| Models | With a fresh profile, check DeepSeek Fast and an unfamiliar model advertising its own window. Record the selected budget source and reserved output. Repeat with a stale saved override, missing metadata and a deliberately small advanced override. Switching back to normal restores the automatic budget. |
| Modes | Verify both narrowing and broadening execution presets through real entry points. Restart the host; the selected policy must persist. Layout, model selection and opting into advanced settings cannot grant permission. |
| Inputs | Use known text, an image with a unique marker and a short recorded phrase. Check the actual provider payload or transcript, content type, size bound, cancellation and unsupported-provider behavior. Distinguish mocked transport tests from real provider/device acceptance. |
| Computer use | An explicitly enabled local session can observe a screenshot and take a permitted action on a disposable test window. Verify cancellation, denied actions, scope changes, stale screenshots and no input after stop. Do not equate successful screenshots with working input. |

Release candidate: follow [Releasing](RELEASING.md) on the candidate SHA. Link
CI runs, packaged artifact digests, clean-install/upgrade smoke results and
platform exceptions. Inspect dependency and code-scanning alerts and the
Scorecard result on the relevant branch. Keep inaccessible, stale or skipped
checks separate from passing checks; an exception is not a clean scan. Keep
the previous artifact available for rollback and test opening a copy of an
existing project before recommending the upgrade.

## 0.2.0: qualification across platforms

1. **Capability matrix.** Publish OS, host, provider, input type, observed
   behavior and limitation. Exercise denied and revoked consent separately.
   Audio must not silently switch to a remote transcriber. Desktop capture must
   not silently include unrelated windows. Require a live receipt or call the
   combination experimental.
2. **Session durability.** Replay saved fixtures through live updates, restart,
   cancellation and reconnect. Verify stable event order and bounded storage.
   Exercise migration on a copy, including unknown event types from a newer
   client. Keep a documented recovery path.
3. **Computer-use comparison.** Freeze task fixtures for menu selection, text
   entry, scrolling and multi-window rejection. Compare screenshot-only with
   an optional video decoder on identical tasks, models, action budgets and
   hardware. Report completion count, mistakes, latency distribution, bytes
   and cost. Include privacy/consent checks and failures. No competitor
   ranking without a matched head-to-head run.
4. **Speed.** Run the long-session and desktop fixtures in [Releasing](RELEASING.md)
   against the last stable tag and the candidate on the same machine. Record
   cold and warm starts separately, peak memory, scrolling and stream latency,
   sample counts and dispersion. Triage regressions before changing thresholds.
5. **Distribution.** Restore per-platform clean packaging, upgrade, uninstall
   and offline-start receipts on the exact build. Match build provenance to
   the download and publish known limitations alongside the artifact.

## From 0.2.0 to 2.0.0

| Milestone | What must be true before promotion |
| --- | --- |
| 0.x stabilization | Version event, provider and policy contracts; run compatibility fixtures across the supported host matrix. Define support and deprecation windows. |
| 1.0 | Document the supported API and storage contracts; demonstrate upgrade, recovery and release rollback from the previous supported version. Publish measured costs for the advertised hardware. |
| 1.x | Introduce candidate replacements alongside old contracts, with opt-in migration, compatibility tests and an accessible export. Track adoption only through explicit user reports or opt-in benchmarks. |
| 2.0 | List each intentional incompatibility and its migration path. Run old-to-new fixture imports, reject newer unsupported formats without writing them, and verify recovery on clean installations. Do not require a breaking release for additive improvements. |

The visual redesign, new paid benchmarks and comparative marketing claims are
not prerequisites for fixing core behavior. A planned test is not a result.
