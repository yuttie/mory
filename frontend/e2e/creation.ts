import YAML from 'yaml';

// A stand-in for how moried gives a note its `created_at` and keeps it (`held` in
// `backend/src/creation.rs`), for the mocked backend to save with. moried's own tests hold the
// real one; this follows it far enough for a test to see a new note given a time, one saved
// again keeping it, and a time given by hand refused in moried's words.

// The time every note the mocked backend makes is given: it has no clock of the page's to read.
export const CREATED_AT = '2026-01-01 09:00:00+09:00';

type Said = { time: unknown } | 'unreadable';

// What `text` says of when it was made: `undefined` for no key, `null` for an empty one.
function said(text: string): Said {
    if (!/^---\r?\n/.test(text)) {
        return { time: undefined };
    }
    const closed = /^---\r?\n([\s\S]*?)^---[ \t]*\r?$/m.exec(text);
    if (closed === null) {
        return 'unreadable';
    }
    try {
        const keys: unknown = YAML.parse(closed[1]);
        if (keys === null || keys === undefined) {
            return { time: undefined };
        }
        if (typeof keys !== 'object' || Array.isArray(keys)) {
            return 'unreadable';
        }
        return { time: (keys as Record<string, unknown>).created_at };
    }
    catch {
        return 'unreadable';
    }
}

function stamped(text: string, time: unknown): string {
    const line = `created_at: ${String(time)}\n`;
    return text.startsWith('---\n') ? `---\n${line}${text.slice(4)}` : `---\n${line}---\n\n${text}`;
}

// What is written at `path` for `content`, over `existing`, or why nothing is.
export function held(path: string, content: string, existing: string | undefined): { content: string } | { refused: string } {
    // A note by its type, `text/markdown`, as moried tells one by its extension.
    if (!/\.(?:md|markdown)$/i.test(path) || path.startsWith('.mory/')) {
        return { content };
    }
    const after = said(content);
    if (existing === undefined) {
        if (after === 'unreadable') {
            return { refused: `"${path}" was not made: its frontmatter is not YAML, so moried cannot give it its \`created_at\`.` };
        }
        if (after.time !== undefined) {
            return { refused: `"${path}" was not made: a new note is given its \`created_at\` by moried, the time it is made, so it cannot carry one of its own. Remove the key from its frontmatter.` };
        }
        return { content: stamped(content, CREATED_AT) };
    }
    const before = said(existing);
    if (before === 'unreadable' || after === 'unreadable') {
        return { content };
    }
    const had = before.time ?? undefined;
    if (had === undefined) {
        return (after.time ?? undefined) === undefined
            ? { content }
            : { refused: `"${path}" was not saved: this note has no \`created_at\`, and one is given only when a note is made. Remove the key.` };
    }
    if (after.time === undefined) {
        return { content: stamped(content, had) };
    }
    return after.time === had
        ? { content }
        : { refused: `"${path}" was not saved: \`created_at\` says when the note was made, so it is not changed. It is \`${String(had)}\`: write it so, or leave the key out and it is kept.` };
}
