// What some reader of a note does not take of its frontmatter whatever its keys mean: fences the
// readers find in different places, and letters YAML has no place for. moried finds these for the
// health page in the notes it has (`extract_listing` in `backend/src/main.rs`); this finds them in the
// text being written, the fences in its words. `fixtures/frontmatter/` holds the two to each other.

/// One of them, in a note's text.
export interface Unread {
    from: number;
    to: number;
    message: string;
}

// The marker, then only blanks to the end of the line, as moried's `is_fence` takes one.
const FENCE = /^---[ \t]*\r*$/;

/// Why the readers of a note do not all find its frontmatter, or find it to end in different places.
export function unreadFence(text: string): Unread | null {
    const isMarked = text.startsWith('\ufeff');
    const start = isMarked ? 1 : 0;
    const lineFrom = (from: number): { from: number; to: number; line: string } => {
        const end = text.indexOf('\n', from);
        const to = end === -1 ? text.length : end;
        return { from, to, line: text.slice(from, to) };
    };
    const opening = lineFrom(start);
    if (!FENCE.test(opening.line)) {
        return null;
    }
    let dots: { from: number; to: number } | null = null;
    let closing: { from: number; to: number; line: string } | null = null;
    for (let at = opening.to + 1; at <= text.length; ) {
        const next = lineFrom(at);
        if (FENCE.test(next.line)) {
            closing = next;
            break;
        }
        if (next.line === '...') {
            dots ??= next;
        }
        at = next.to + 1;
    }
    if (isMarked) {
        return closing === null ? null : {
            from: 0,
            to: opening.to,
            message: 'The frontmatter follows a byte order mark, which the listing passes over and moried\'s tools do not: they find no frontmatter. Remove the mark.',
        };
    }
    if (opening.line.replace(/\r+$/, '') !== '---') {
        return closing === null ? null : {
            from: opening.from,
            to: opening.to,
            message: 'The opening `---` has blanks after it, which the listing allows and moried\'s tools and the web app\'s editors do not: they find no frontmatter. Remove them.',
        };
    }
    // The tools refuse a note whose lines end so in so many words.
    if (opening.line.endsWith('\r')) {
        return null;
    }
    if (dots !== null) {
        return {
            from: dots.from,
            to: dots.to,
            message: 'The frontmatter ends with `...`, which the listing and the web app do not take for its end: they read no frontmatter, or read on to a later `---`. End it with `---`.',
        };
    }
    return closing === null || closing.line === '---' || closing.line.endsWith('\r') ? null : {
        from: closing.from,
        to: closing.to,
        message: 'The closing `---` has blanks after it, which the listing and the web app allow and moried\'s tools do not: they read on past it. Remove them.',
    };
}

/// The letters moried's YAML reader takes nowhere, so that one, pasted in unseen, loses the note all of
/// its frontmatter. `yaml` takes them.
export function controlCharacters(source: string): Unread[] {
    // eslint-disable-next-line no-control-regex
    return [...source.matchAll(/[\0-\x08\x0B\x0C\x0E-\x1F\x7F-\x84\x86-\x9F\uFFFE\uFFFF]/g)].map(({ 0: letter, index }) => ({
        from: index,
        to: index + 1,
        message: `Control characters are not allowed: this is U+${letter.charCodeAt(0).toString(16).toUpperCase().padStart(4, '0')}, and moried reads no frontmatter that holds one`,
    }));
}
