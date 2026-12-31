# 0005: The image of a row is a file its cell names

## Status

Accepted, 2026-12-31.

## Context

A record may have an image that tells it from the others at a glance: a photograph of a thing, or the icon of a web site beside the address of one of its pages. A cell of a table holds text, so a column of images needs a text that stands for one.

Such images differ in size by a factor of a thousand, from an icon of 2 KB to a photograph of some megabytes. Many rows may have the same one, as pages of one web site do.

## Options

1. **The image itself, in the cell as a `data:` URI.** A row is whole by itself. An icon of 2 KB makes a cell of 2.7 KB, though, again in each row that has it, and nobody can read the file in a text editor or a spreadsheet any more. A photograph cannot be kept so at all, as a table goes on in another file after 256 KiB ([0004](0004-table-goes-on-by-size.md)).
2. **The address of the image on the web.** The cell is short and nothing is kept. The image is gone when its site is, and each look at the table tells that site of it.
3. **A file found by a rule**, such as one named by the row's key. The table needs no column for it, but a rule says nothing in the CSV file of there being an image, and gives each row a file of its own even where the images are the same.
4. **A file of the repository, by its path in the cell.** It is what a note does with an image it shows, and works for an icon and a photograph alike. The image has to be in the repository before the row names it.

## Decision

Option 4: a column of the type `image`, whose cells hold a path from the directory of the table's note or, after a leading `/`, from the root. It is written as the file is named, without the `%20` a link would have for a space.

- **It is a type rather than text.** The web app draws the image, moried refuses a path no image is at and reports one whose file is gone, and a file moved or renamed is followed by the cells that name it. A column of text would have none of this.
- **A file is an image by the end of its name**: `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.avif`, `.svg`, `.bmp` or `.ico`, the ones a browser draws. A path is thus judged without reading the file, by moried and the editor's marks alike.
- **It is drawn within the row's height**, since the rows out of sight are taken to be as tall as the rest. The form of the row shows it larger.
- **It cannot be the key of its table**, which a relation shows as the name of a row.
- **The path is not looked in when rows are narrowed by words**, as the image is shown in its place. Otherwise a word in the name of an icon would find every row that has it.

moried converts the images it serves to WebP at the lowest quality, which suits a photograph shown in a note. An icon comes out blurred, so an image of at most 32 KiB is served as it is, and an ICO file of any size, which would come out as an animation of the sizes it holds. An SVG is converted whatever its size, as it may hold a script, and one that cannot be is served with a `Content-Security-Policy` that keeps a browser from running it. Semantic search describes each image of the repository with a request to a model, and leaves out those of at most 64 pixels a side: an icon says little a search would ask for, and a table may name thousands.

## Consequences

- One file serves every row that names it. A name made from the image's content, such as `example.com-1a2b3c4d.png`, keeps two different images from taking one name.
- The image is in the repository before the row, so an image and the row naming it are two commits.
- Deleting an image that rows name is not refused. Their cells are then reported and show the path.
- An image no row names any more stays until it is deleted by hand.
- The web app draws images and has nothing to choose or add one with in the form: the path is typed there, and the file is uploaded as any other.
