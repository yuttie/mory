# 0002: What an action gives a row is all under `set`

## Status

Accepted, 2026-12-26.

## Context

Every action begins a row from the column defaults ([0001](0001-row-actions-begin-from-defaults.md)). Since nothing is taken unasked from the row a row action is taken of, whatever is taken has to be named, and this record is about how.

It was first built as two keys: `copy`, a list of the columns taken from the row, and `set`, giving others a value. A column could be under both, where `copy` did nothing. `copy` also had no place beside `into`, whose columns are another table's, and was refused there. A key that does nothing where it stands is better made impossible to write than reported.

`edit` says something else: which fields are shown first. The next set of an exercise takes its weight from the set before and shows it to be changed, so a column may well be both given a value and under `edit`.

## Options

1. **Keep `copy` beside `set`, and refuse a column under both.** The shortest to write, but what is wrong is only said afterwards, and `into` stays an exception.
2. **One operation for each column**, as `day: { op: set, value: =today }` and `food: edit`. A column is there once, but it cannot be both given a value and edited, `{ op: copy, value: 3 }` is a new way to write what means nothing, and `into` would stand among the names of columns.
3. **A value and an `edit` for each column**, as `weight: { value: =weight, edit: true }`. Nothing is left to contradict, but every field to be shown is long to write.
4. **`set` alone, taking a value from the row by a formula**, as `weight: =weight`, which `into` needed already.

## Decision

Option 4. `set` alone gives a column another value than its default, in `actions`, `row_actions` and `into` alike. In a row action that may be a formula of the row it is taken of, and a column alone, as `=weight`, is what that row holds. `edit` chooses the fields shown first and changes no value.

A recorded column alone is taken as it is written in the file, `1.50` staying `1.50`, and is not worked out by moried, so recording one row after another in the same table does not wait for it.

## Consequences

- A column has one place to be given a value, and YAML refuses the same key twice, so no value given is passed over.
- The name of each column taken from the row is written twice, and one with a space or a sign in it between backquotes and YAML's quotes: ``'=`protein [g]`'``. The editor offers them so.
