// A link in a note to another file of the repository, or an image's address, read as GitHub and
// most editors read one: from the repository's root when it starts with `/`, and from the directory
// of the note it is in otherwise. Either way it says nothing of where the app is served from, so a
// note links alike wherever it is read, under any root path or none.

export interface LinkedFile {
    // The file's path in the repository.
    path: string;
    // What follows the path in the link, its `?` or `#` included, as written.
    rest: string;
}

// A URL with a scheme of its own, such as `https:` or `mailto:`, as the browser tells one apart:
// `plot-2024-01-01T09:30.png` is one too, which `./plot-2024-01-01T09:30.png` is not.
const SCHEME = /^[a-z][a-z0-9+.-]*:/i;

// The file a note's link names, or `null` for a link that names none: one to another site, one
// within the page, and one that climbs out of the repository. `notePath` is the linking note's
// path, without which only a link from the root names a file.
export function linkedFile(href: string, notePath: string | undefined): LinkedFile | null {
    if (href === '' || SCHEME.test(href) || href.startsWith('//') || href.startsWith('#') || href.startsWith('?')) {
        return null;
    }
    const end = href.search(/[?#]/);
    const written = end === -1 ? href : href.slice(0, end);
    const rest = end === -1 ? '' : href.slice(end);

    let target = written;
    try {
        target = decodeURIComponent(written);
    }
    catch {
        // A `%` that encodes nothing is part of the name, as the link has it.
    }

    const segments: string[] = [];
    if (!target.startsWith('/')) {
        if (notePath === undefined) {
            return null;
        }
        segments.push(...notePath.split('/').slice(0, -1));
    }
    for (const segment of target.split('/')) {
        if (segment === '' || segment === '.') {
            continue;
        }
        if (segment === '..') {
            if (segments.length === 0) {
                return null;
            }
            segments.pop();
            continue;
        }
        segments.push(segment);
    }
    if (segments.length === 0) {
        return null;
    }
    return { path: segments.join('/'), rest };
}

// The path of the file a cell of a table names, or `null` for a cell that names none. It is found as a
// link in the table's note is, but written as the file is named, where a link would write a space as
// `%20`, end the path at a `#` and take what precedes a `:` for a scheme.
export function namedFile(path: string, notePath: string): string | null {
    const link = encodeURI(path).replace(/[?#]/g, encodeURIComponent);
    return linkedFile(link.startsWith('/') ? link : `./${link}`, notePath)?.path ?? null;
}
