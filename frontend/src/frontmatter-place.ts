// Where in a note's frontmatter a cursor is, as YAML reads the place: under which keys, and at a key
// or a value. It is asked at every key typed, so of frontmatter that is mostly not yet whole.

import YAML from 'yaml';

import { MORIED_SCALARS } from '@/frontmatter';
import type { MetadataPath } from '@/metadata-shape';

/// The span of a note's frontmatter between its fences, from the start of its first line. `to` is
/// where the closing fence starts, or where an unfinished block ends.
export interface FrontmatterSpan {
    from: number;
    to: number;
    closed: boolean;
}

/// Where the frontmatter of a note is, or `null` when it has none.
///
/// A block is written from its opening fence down, so one not yet closed counts too, up to its first
/// blank line: further down is as likely the note's body.
export function frontmatterSpan(text: string): FrontmatterSpan | null {
    const open = /^---[ \t]*(?:\r?\n|$)/.exec(text);
    if (open === null) {
        return null;
    }
    const from = open[0].length;
    const close = /^---[ \t]*$/m.exec(text.slice(from).replace(/\r(?=\n)/g, ' '));
    if (close !== null) {
        return { from, to: from + close.index, closed: true };
    }
    if (!open[0].endsWith('\n')) {
        return null;
    }
    const blank = /^[ \t]*\r?$/m.exec(text.slice(from));
    return { from, to: blank === null ? text.length : from + blank.index + blank[0].length, closed: false };
}

/// Whether an offset is inside the frontmatter, where what is typed is YAML.
export function isInFrontmatter(span: FrontmatterSpan | null, offset: number): boolean {
    return span !== null && offset >= span.from && (span.closed ? offset < span.to : offset <= span.to);
}

export interface FrontmatterPlace {
    /// The keys and positions the cursor is under. At a key, those of the mapping it is a key of.
    path: MetadataPath;
    at: 'key' | 'value';
    /// The text there, within the note, and what of it stands before the cursor.
    from: number;
    to: number;
    typed: string;
    /// The quote the text is in, if any; `from` and `to` are then inside it.
    quote: '"' | '\'' | null;
    /// Whether it is within `{}` or `[]`, where a mapping or a list cannot be written on lines.
    flow: boolean;
    /// Whether a value stands on the line of its own key, where only a value fits: a mapping's keys
    /// start on the next.
    besideKey: boolean;
    /// Whether the key is followed by its colon already.
    hasColon: boolean;
    /// Whether something else stands where a key or a value would go, so that one written there
    /// would run into it or take its place.
    taken: boolean;
    /// How far the text is from the first character of its line that is not a space.
    indent: number;
    /// What the frontmatter holds, the text at the cursor left out.
    metadata: unknown;
}

// Whatever can be read of it, and that as moried reads it: `007` is text, a tag or an event's name.
const LENIENTLY = { strict: false, uniqueKeys: false, ...MORIED_SCALARS };

// Stands for the cursor in the text parsed: a character no note writes, of the kind that may be
// anywhere in a plain scalar.
const CURSOR = '\uE000';

interface Found {
    path: (string | number)[];
    at: 'key' | 'value';
    scalar: YAML.Scalar;
    flow: boolean;
    // Where the key it is the value of ends.
    keyEnd: number | null;
}

function holdsCursor(node: unknown): node is YAML.Scalar<string> {
    return YAML.isScalar(node) && typeof node.value === 'string' && node.value.includes(CURSOR);
}

const nameOf = (key: unknown): string => String(YAML.isScalar(key) ? key.value : key);

function find(node: unknown, path: (string | number)[], keyEnd: number | null, flow: boolean): Found | null {
    if (holdsCursor(node)) {
        return { path, at: 'value', scalar: node, flow, keyEnd };
    }
    if (YAML.isMap(node)) {
        const inFlow = flow || node.flow === true;
        for (const { key, value } of node.items) {
            if (holdsCursor(key)) {
                return { path, at: 'key', scalar: key, flow: inFlow, keyEnd: null };
            }
            const end = YAML.isNode(key) ? key.range?.[1] ?? null : null;
            const found = find(value, [...path, nameOf(key)], end, inFlow);
            if (found !== null) {
                return found;
            }
        }
    }
    if (YAML.isSeq(node)) {
        for (const [index, item] of node.items.entries()) {
            const found = find(item, [...path, index], null, flow || node.flow === true);
            if (found !== null) {
                return found;
            }
        }
    }
    return null;
}

/// What frontmatter holds, as far as it reads; `null` where it does not.
export function valuesOf(source: string): unknown {
    try {
        return YAML.parseDocument(source, LENIENTLY).toJS();
    }
    catch {
        // An alias that names nothing, or too many of them.
        return null;
    }
}

// Whether a key or a value written over `from` to `to` would run into something else, or put it out
// of its place. `text` ends with the frontmatter, and `runsOn` says that what is there goes on over
// the lines below, as a plain text does.
function isTaken({ at, flow }: Found, text: string, from: number, to: number, typed: string, runsOn: boolean): boolean {
    const before = text.slice(text.lastIndexOf('\n', from - 1) + 1, from);
    const after = text.slice(to);
    // Against a word the cursor is in it, and against anything else before it or after it: a text in
    // quotes, a list, an anchor, a comment, the dash of an item, the bracket that ends a list begun on
    // a line above.
    if (typed === '' && (/[^\s[{,]$/.test(before) || /^(?:#|[ \t]*(?:[&*!|>"'{[]|[-?](?=\s|$)))/.test(text.slice(from)) || (!flow && /^[\]}]/.test(text.slice(from))))) {
        return true;
    }
    if (/^[ \t]*:(?=\s|$)/.test(after)) {
        return false;
    }
    if (flow) {
        return typed === '' && (runsOn || !/^[ \t]*(?:[,\]}\n]|#|$)/.test(after));
    }
    // How far in the next line starts: further than this one, or an item beside it, it would come
    // under what is written here.
    const below = /^.*\n(?:[ \t]*(?:#.*)?\n)*( *(?:- )?)[^\s#]/.exec(after)?.[1].length ?? 0;
    return !/^[ \t]*(?:\n|#|$)/.test(after)
        || (at === 'value' ? runsOn : !/^[ -]*$/.test(before))
        || below > before.length;
}

/// Where in the note's frontmatter `offset` is, or `null` outside it and where nothing of the schema
/// is written: in a comment, in a text of several lines, and past the end of a value.
export function placeAt(text: string, offset: number): FrontmatterPlace | null {
    const span = frontmatterSpan(text);
    if (span === null || !isInFrontmatter(span, offset)) {
        return null;
    }
    const cursor = offset - span.from;
    const source = text.slice(span.from, offset) + CURSOR + text.slice(offset, span.to);
    const document = YAML.parseDocument(source, LENIENTLY);
    const found = find(document.contents, [], null, false);
    const range = found?.scalar.range;
    if (found === null || !range) {
        return null;
    }
    const { type } = found.scalar;
    const quote = type === YAML.Scalar.QUOTE_DOUBLE ? '"' : type === YAML.Scalar.QUOTE_SINGLE ? '\'' : null;
    if (quote === null && type !== YAML.Scalar.PLAIN) {
        return null;
    }
    const start = range[0] + (quote === null ? 0 : 1);
    const typed = source.slice(start, cursor);
    if (typed.includes('\n')) {
        return null;
    }
    const after = source.slice(cursor + CURSOR.length, range[1]);
    const runsOn = after.includes('\n');
    // A plain text takes in the lines after it that are indented further, and a quote not yet closed
    // the rest of the frontmatter. No key of mory's holds a space, so a word after one being typed is
    // a key of its own: `byday` in `{ in| byday: [mon] }`.
    const rest = quote !== null
        ? (!runsOn && after.endsWith(quote) ? after.slice(0, -1) : '')
        : (found.at === 'key' ? /^\S*/ : /^.*/).exec(after)![0].trimEnd();
    const lineStart = source.lastIndexOf('\n', start - 1) + 1;
    const from = span.from + start;
    const to = offset + rest.length;
    return {
        path: found.path,
        at: found.at,
        from,
        to,
        typed,
        quote,
        flow: found.flow,
        besideKey: found.at === 'value' && found.keyEnd !== null && !source.slice(found.keyEnd, start).includes('\n'),
        hasColon: /^["']?[ \t]*:(?=\s|$)/.test(text.slice(to, span.to)),
        taken: quote === null && isTaken(found, text.slice(0, span.to), from, to, typed, runsOn),
        indent: start - lineStart - (/^ */.exec(source.slice(lineStart))?.[0].length ?? 0) - (quote === null ? 0 : 1),
        // Read again without the text at the cursor: with it, a key not yet followed by its colon
        // goes on into the line below, and `re` above `start: 2026-12-24` is the one key `re start`.
        metadata: valuesOf(text.slice(span.from, from) + text.slice(to, span.to)),
    };
}
