// What a new note begins with when it is made from another file: a copy of a note, or a template.

import YAML from 'yaml';

import { hasKey, sameValue, splice } from '@/frontmatter';
import { trimmedEnd, valueOf, wholeLines } from '@/tasks-yaml';

const CREATION_TIME = 'created_at';

/// The text without the `created_at` of its frontmatter, which says when the file it was taken from
/// was made. A new note is given its own by moried, which refuses one that brings another's.
///
/// Every other byte stays, comments and layout included. Frontmatter this cannot take the key out of
/// and leave meaning the rest, such as one written as a single `{…}`, is returned as it is, for its
/// author to edit: moried says so when it is saved.
export function withoutCreationTime(text: string): string {
    // Sticky, since `^` is the start of any line: frontmatter opens on the first.
    const block = /(\uFEFF?---[ \t]*\r?\n)([\s\S]*?)^---[ \t]*\r?$/my.exec(text);
    if (block === null) {
        return text;
    }
    const [, open, source] = block;
    const document = YAML.parseDocument(source);
    const before = valueOf(document);
    const pair = YAML.isMap(document.contents)
        ? document.contents.items.find((item) => hasKey(item, CREATION_TIME))
        : undefined;
    if (before === undefined || pair === undefined || !hasKey(pair, CREATION_TIME)) {
        return text;
    }
    const from = pair.key.range![0];
    const range = YAML.isNode(pair.value) && pair.value.range ? pair.value.range : pair.key.range!;
    const lines = wholeLines(source, from, trimmedEnd(source, from, range[1]));
    const rest = splice(source, lines.from, lines.to, '');
    const { [CREATION_TIME]: _, ...kept } = before;
    return sameValue(valueOf(YAML.parseDocument(rest)), kept)
        ? open + rest + text.slice(open.length + source.length)
        : text;
}
