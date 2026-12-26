# 0003: A checkbox that must say is asked as Yes or No

## Status

Accepted, 2026-12-27.

## Context

Some answers of yes or no change from row to row, as whether an expense was paid in cash. Where one is forgotten, nothing in the row shows it: a checkbox left unticked reads the same whether the answer is no or nobody looked at it.

`required: true` did not help. moried refuses a new row whose required cell is empty, but the dialog filled a required checkbox in with `false` by itself, so it was never empty and `required` came to nothing.

## Options

1. **Take it over from the row before**, by the action that begins the next. Nothing to press where it stays the same, but where it changes it is wrong without a word, and the first row is not asked for at all.
2. **Say it by the row a relation names**, with one there for each answer, as a shop paid in cash and the same shop paid by card. Picking one answers it, but what is one thing is then two, with its sums split between them.
3. **A `choice` of two options in place of the checkbox**, required and with no default. It is asked already, but a formula cannot reckon with it as with a checkbox, which is 1 or 0.
4. **Ask a required checkbox that has no default as Yes or No, with neither chosen.**

## Decision

Option 4. The dialog draws such a checkbox as two chips and adds no row until one is pressed. One with a default is a checkbox as before, begun from that default: whoever writes `default: false` says that a no may go unsaid. One that is not required is a checkbox too, and may stay empty.

## Consequences

- `required` means the same for a checkbox as for any other column: the cell is filled in by somebody, or by a default the schema names.
- It costs one press for each new row, unless the action that begins the row gives the column a value. An action whose `edit` leaves the column out shows the question only once Add is refused, so `edit` is best made to list it.
- A checkbox made required reports each row that holds nothing, until the row says one or the other.
- A row changed later shows its answer in the same way, and may change it but not take it back to none. One that never held any keeps its empty cell through a change of its other columns.
