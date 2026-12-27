---
name: decision-record
description: Evaluate and record an OnerOS DE architecture decision in DECISIONS.md. Use when choosing between technical options (Smithay, X11 model, IPC, toolkit, process boundaries, resource budgets), closing an open question, or changing an agreed decision.
---

# Decision record

`OnerOS-DE-docs/docs/DECISIONS.md` is the source of truth. Status words are defined in `docs/README.md`: Agreed, Planned, Candidate, Future goal, Open.

1. Find the related decision, proposal or open question. If an Agreed row already covers it, say so first.
2. State the question, and the constraints that actually separate the options.
3. Compare two to four real options, including doing nothing yet. Check facts against current sources and run `platform-check` on new dependencies.
4. If the answer depends on behaviour or resource use, propose the smallest prototype that would settle it, with what result would favour which option.
5. Recommend one option.

**Only the user makes something Agreed.** Until they confirm, record it as Candidate or as a proposal.

After confirmation, add the next `D-NNN` row to the table and a section below it:

```markdown
### D-NNN: Title (YYYY-MM-DD)

**Context:** ...
**Decision:** ...
**Alternatives:** ... and why not
**Consequences:** ... including what gets harder
```

Do not reuse or renumber IDs. When a decision is replaced, keep the old row and mark it superseded. Remove the open question it answers, then search the other documents for statements that are now wrong.
