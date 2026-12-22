<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Copyright (C) 2026 AG064 -->

# Working stream

Each turn has its own disclosure. The answer streams outside it; intermediate
answers, provider-supplied visible reasoning and tool evidence belong inside it.
A pending submission cannot display the preceding turn's work. The disclosure
uses the same run key before and after the answer is saved.

Tool receipts follow the reply's saved byte-offset anchors (not filename or
completion-time order). A multi-file write uses the runtime's committed
mutation summary, in its original path order, with the existing preview limit.
Commands display a label and terminal state without arguments; cancelled,
failed and skipped are distinct. The file-diff index below the events is a
summary, not a reconstruction of event order.

History cannot recover data the original run did not record. Legacy calls
without reply anchors appear as unplaced steps, not at invented positions.
Failed/interrupted messages carry their terminal state within the disclosure.
Setup, approval and actionable runtime errors may still appear separately.
This does not store raw commands, tool stderr, file contents or hidden model
reasoning as new chat evidence.
