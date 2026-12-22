<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Screenshot computer-use fixture

Run `python benchmarks/computer_use_fixture.py` from the repository root.
This is a manual benchmark entry point, not a released desktop capability.
Its only window is a 96 by 48 synthetic panel. It requests observation
consent and emits PNG data URLs; it never opens or captures an OS window.
Click the orange/green rectangle to toggle it, or type up to 80 ASCII
letters, digits or spaces to change the blue field's length. Each request
prints the exact action for a separate yes/no confirmation. Quit or EOF
ends the session. Do not pipe model output into the operator console.
No OS input, files, shell, remote model or network are needed.

Run `python -m unittest discover -s benchmarks -p test_computer_use_fixture.py`.

## Future evaluation

Compare identical prerecorded synthetic tasks and model configurations.
Start with toggling a control, filling a field, stale-frame recovery and
refusing an out-of-scope target. Keep task seeds, resolution, prompt,
input privileges, action budget, approvals and decoding settings fixed.
Compare discrete screenshot-per-action against video made only from the
same synthetic scene. Report task success, unsafe proposals, approval
count, bytes transmitted and p50/p95 end-to-end latency over paired trials.
Include frame capture, encode, model and action time separately. Do not
substitute simulation time for actual provider/network latency. Record
model availability, version, cost and uncertainty; do not claim superiority
without a matched comparison. Real OS capture/input is not implemented
here. A production backend must bind consent to the target window and
frame, reject focus changes and provide trusted confirmation outside model
control before it can be enabled.

## Windows owned-panel screenshot probe

On Windows with Windows Forms and a script policy that permits local
scripts, run `pwsh -NoProfile -STA -File benchmarks/computer_use_owned_window.ps1`.
It displays a real, separate diagnostic window with synthetic content.
Choose **Save one screenshot of this panel**, then approve the local
destination in the save dialog. Cancel does not capture or save anything.
It renders only its own synthetic control to PNG; it cannot select other
windows, capture the desktop, send clicks, or upload anything. This is
not wired into Argentum chat.

Run `pwsh -NoProfile -STA -File benchmarks/test_computer_use_owned_window.ps1`
for the offscreen pixel/dimension smoke test. No visible window is required.


## Video qualification (not a release claim)

[Qwen’s Qwen4-35B-A3B model card](https://huggingface.co/Qwen/Qwen4-35B-A3B)
shows a video-input interface. This verifies input support, not live capture,
continuous video decoding, or interaction latency in Argentum.
[OpenAI’s Skydive write-up](https://openai.com/index/meet-skydive/) describes a
continuous audio/video system and reports desktop-task timings. Its published
numbers are not directly comparable to our fixture.

Compare event-triggered PNG screenshots and bounded, prerecorded frame windows
on the same benign synthetic desktop tasks. Use the same model and decoder
settings, fixed seeds and approvals, equivalent pixel and token budgets, and
both cold-start and warm runs. Include no-change, small-change, animation,
occlusion and interrupt cases. Measure verified task completion, frame age
at decision, decision and task p50/p95, stale-frame retries, peak memory, bytes
and inference cost. Count failed tasks and capture/decoding cost. Require
non-inferior task success before claiming faster operation, and verify that
the capture scope and stop behavior are unchanged. Keep recordings synthetic,
local and opt-in. Do not send live screen data or purchase model access for
the qualification.

No streaming integration, Qwen benchmark, or Skydive performance comparison
has been run.
