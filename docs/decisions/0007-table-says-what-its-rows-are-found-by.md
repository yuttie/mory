# 0007: A table says what its rows are found by

## Status

Accepted, 2026-12-31.

## Context

The search finds notes by their text, a passage of some hundred words at a time, and passed over the CSV files the rows of a table are in. Some tables are kept to be searched, such as one of web pages with a title, tags and a summary each. Most are not: a year of purchases or of weights holds the same few words hundreds of times, and its rows answer no question the search is asked.

Semantic search has each passage embedded by OpenAI, which costs money and sends its text there, and compares a query with every one.

## Options

1. **Search every table.** Nothing has to be said. But the same words over and over bury the notes, every number and date is embedded, and what a row is called has to be guessed.
2. **A switch for the whole table**, as `search: true`. One word to write. But the addresses, dates and amounts of each row are then searched and embedded with its words, and which column names the row is still a guess.
3. **The columns to search, named in the schema**, as `search: [title, tags, summary]`. The reader has to choose them. In return it says what is sent to OpenAI, and the order can say which one names the row.

## Decision

Option 3. A table without `search` stays out of the search.

- **The first column that is not empty names the row** in what is found, and the others are its text.
- **Only what is recorded is searched, as it is written.** A formula is refused, since what it comes to may change with a row of another table; a note, since it is found by itself; an image and a checkbox, since they hold nothing to look for.
- **A row is known by what it holds in those columns and by the table's key**, not by where it is. A row added then leaves the others as they were embedded, though it changes the file they are in.
- **Notes and rows are ranked apart, by words**, and taken in turns, and each has at least half the places in a result where there are as many of them. A row of ten words holds those asked for more densely than a passage of five hundred can. In one order, among 3,000 generated rows, a note that said both words of a query several times stood behind all 49 rows listed. Hybrid takes them in turns by meaning too, or 100 rows closer to a query leave no note in its result that is found by meaning alone.

## Consequences

- Rows that read alike in the columns searched are found as one, the last of them, unless the table has a key.
- The regular expressions of Grep search the CSV files as they are, whatever the schema says.
- Changing `search`, or which column is the `key`, has every row of the table embedded again.
- A cell has no limit, where the passages of a note do. Search by meaning goes by the first 8 KB of a row, and a result gives the start of a long one.
