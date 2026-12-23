// What some reader of a note does not take of its frontmatter whatever its keys mean: letters YAML has
// no place for. moried finds these in the notes it has, for the health page; this finds them in the
// text being written.

/// One of them, in a note's text.
export interface Unread {
    from: number;
    to: number;
    message: string;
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
