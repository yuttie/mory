# 0001: An action begins a row from the column defaults

## Status

Accepted, 2026-12-26.

## Context

The `table:` block of a note may name actions that begin a new row for the reader to complete. `actions` are taken of no row, `row_actions` of a row that is there, and a row action with `into` adds the row to another table.

As first built, a row action took the whole row over, except its key, notes and formulas, unless it named the columns to take, and then it took only those. What it meant to leave a column out therefore depended on what else was written, which was hard to follow. `actions` and `into` began from the column defaults in either case, so there were two models to learn.

## Options

1. **Take the whole row unless the action names columns**, as first built. `{}` takes a row over, but a column left out means two things.
2. **Always take the whole row, and name what not to take.** `{}` takes a row over here too. `actions` and `into` still begin from the defaults, so two models remain. A column that should have been named and was not keeps the value of the row before, which is easy to miss, and one whose default is `=now` keeps the old time.
3. **Always begin from the defaults, and name what to take.**

## Decision

Option 3. In `actions`, `row_actions` and `into` alike, each column begins with its default, or empty where it has none, unless the action says otherwise of that column. How an action says so is a decision of its own.

## Consequences

- A column left out means the same in every action, and a time whose default is `=now` is new in each row without being named.
- `{}` begins the same row as the plain Add button.
- Taking a whole row over means naming every column, and a column added to a table later is not taken until it is named. A short way to take them all can be considered when it is needed.
