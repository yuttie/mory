# 0006: A hidden folder keeps a file out of the lists

## Status

Accepted, 2026-12-31.

## Context

Some files are there for others to use rather than to be looked at, such as the icons the rows of a table name ([0005](0005-image-of-a-row-is-a-file.md)). There may be thousands. In a list its reader looks through, such as the Media tab of the Files view, they bury the photographs.

The note tree and the Notes tab already left out what is in a hidden folder, one whose name begins with a dot. The other tabs did not.

## Options

1. **A setting that names the paths to leave out**, under `.mory/`. Any file can be left out wherever it is. But the setting has to follow each file that is moved, says nothing to whoever reads the repository without mory, and is one more thing to know when a file is missing from a list.
2. **Leave out what a table names.** Nothing has to be said at all. But a table names photographs as well as icons, and those would be gone from Media too. A file would also come and go with the rows that name it.
3. **Leave out small images.** It would do for icons alone, not for the next kind of file, and a small drawing would be lost.
4. **A hidden folder.** Where the file is says it, to file managers and `ls` as well, and it is kept as the file is moved with its folder. The file has to be put there, and its path has a dot in it.

## Decision

Option 4: a file that is not to be come upon among the others is kept in a hidden folder, and the lists there are to look through leave out what is in one.

- **It is hidden from those lists alone.** Search, links, renames and the health page take it as any other file. The aim is that lists can be read, not that the file cannot be found: a text kept so is there to be searched, and a broken file is broken wherever it is.
- **All, in the Files view, lists it.** There has to be one place where every file is seen.
- **A folder has to be hidden, not the file.** One whose own name begins with a dot, such as `.site.png`, is listed under Media.
- **Templates and events are listed wherever they are**, as the menu and the calendar that use them take them from anywhere.
- **`.tasks/`, `.events/` and `.mory/` are excepted.** They are hidden from the notes because other views draw what they hold, not because nobody is to see it: an image attached to a task is listed under Media.

## Consequences

- A feature that writes files of this sort puts them in a hidden folder and needs no setting for it.
- A file already in a hidden folder that is no note, such as a PDF, is no longer under Media or Uncategorized. Moving it to another folder lists it again.
- A new list has to say whether it is one to look through, and if so leave these files out.
