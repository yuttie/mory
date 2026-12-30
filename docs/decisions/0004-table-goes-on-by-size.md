# 0004: A table goes on in another file once one is large

## Status

Accepted, 2026-12-30.

## Context

The rows of a table were in one CSV file. Git keeps the whole of a file at each commit that changes it, compressed but not as a difference, until `git gc` packs the repository. moried commits each row as it is recorded, so what a row costs grew with the table. With made-up rows of 0.7 KB, 18 MB in all, each row added 11.5 MB to the repository, and the web app read the 18 MB again after it.

Packing gives the room back, but only afterwards. It lowers neither what is written for each row nor what is sent.

A table is any kind of record, so what parts it has to hold for all of them, whichever columns they have.

## Options

1. **One file a month, by a date column.** The name says which rows are in it. A table need not have a date, though, and one with several needs a key in the `table:` block to choose. A row whose date is corrected has to move to another file, and one without a date has none to be in.
2. **One file a month, by when a row was added.** It needs no column, but the file says something of its rows that no column holds, and that a row added late, or copied in from elsewhere, makes misleading. As with option 1, a table seldom added to becomes many files of a few rows, and one added to by the thousand a month is as large as before.
3. **By size: a row goes to the last file, and begins the next where that is full.** Every table is parted alike, with nothing to set, and one that stays small is never parted. A name says nothing of what is in the file.

## Decision

Option 3. A row is added to the last file of its table unless that is over 256 KiB, and begins the next one then: `item.csv`, `item.2.csv`, `item.3.csv`. No key in the `table:` block says anything of it.

- **The table is one, and `item.csv` names it.** Its files are read together in the order of their numbers, and a relation or a formula names the first, whether or not it is there. Naming another is reported, since a table with two names could be named by one that is later gone.
- **A number is a place in the order and nothing more.** It says neither when the rows were recorded nor how many files there are. A missing number therefore means nothing is wrong, and is not reported.
- **Nothing is moved between files.** A change writes the file its row is in. A file larger than the limit stays as it is, and one emptied by deletions stays with its columns, and takes the next row if it is the last.
- **Each file has a header of its own.** A column is found by its name, and one that a file lacks is empty in its rows, so that a column added later is written only where it is used.
- **Only a note's table goes on in other files.** A CSV file no note declares is a table by itself, as nothing says that another belongs to it. `item.2.csv` beside an `item.2.md` that declares a table is that table's, and saving or deleting such a note is refused where the rows would go from one table to another by it.
- **The numbers are 2 to 999**, without leading zeros. Four digits are mostly a year, by which somebody keeps files of their own: `budget.2026.csv` beside `budget.csv`.

A commit holds a compressed copy of the file it changes, and the browser reads that file's rows again, so 256 KiB bounds what a row costs of either, and half of it is the average. A lower limit would cost less and part tables that are no trouble whole: one of short rows takes some thousands of them before it is parted. The limit is not written anywhere in the notes and can be changed, as files made under another are read as ever.

## Consequences

- In the table above a row now adds between 1 KB and 170 KB to the repository, by how full the last file is, and the web app is sent between 1 KB and 270 KB. It is shown as written in 0.3 s to 0.4 s instead of 2.5 s, with moried and the browser on one machine.
- A table opened outside mory is in several files once it is large, and they have to be read together there, as with `pandas.concat`. Their names sort as text, `item.10.csv` before `item.2.csv`.
- Finding the file a row is in takes a search of the files, since no name says it.
- A file named so by hand beside a declared table gives the table its rows, as does one there already when the table is declared. A column the table has not is reported with the name of the file it is in.
- The version of a table of several files names a Git tree of them that no commit refers to. A `git gc` may clear such a tree away, and a change made of so old a version is then refused and asks for the table to be read again.
