<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Working stream

Each turn has its own disclosure. Intermediate answers, provider-supplied visible
reasoning and tool evidence belong inside it. While a run works, nobody knows yet
which answer is the last, so each one stays at its own step inside the open
disclosure and later steps are added after it. Nothing already shown moves until
the run ends, when the last answer is placed below the folded disclosure. While
the disclosure is closed, the newest answer shows below it. A reply without
thinking or tool calls has no disclosure.
A pending submission cannot display the preceding turn's work. The disclosure
uses the same run key before and after the answer is saved.

The disclosure is open while the turn runs and folds when the answer is saved.
Closing it during the turn keeps it closed for that turn. The step the agent is
thinking in shows its thinking as it streams and folds when a tool call or the
answer starts.

Tool receipts follow the reply's saved byte-offset anchors (not filename or
completion-time order). A multi-file write uses the runtime's committed
mutation summary, in its original path order, with the existing preview limit.
Commands show the command line and terminal state; cancelled, failed and
skipped are distinct. Values that look like secrets show as `***`: values of
names and flags such as `API_TOKEN` or `--password`, authorization headers,
passwords in web addresses, and key-shaped text. This works by pattern, so a
secret in an unusual place can still show. Approvals show the exact command.
Text typed by desktop control is never shown. The file-diff index below the events is a
summary, not a reconstruction of event order.

History cannot recover data the original run did not record. Legacy calls
without reply anchors appear as unplaced steps, not at invented positions.
Failed/interrupted messages carry their terminal state within the disclosure.
Setup, approval and actionable runtime errors may still appear separately.
This does not store tool stderr, file contents or hidden model reasoning as new
chat evidence.
