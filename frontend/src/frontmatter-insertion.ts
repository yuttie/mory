// Putting an example in a note's text, wherever in its frontmatter it belongs.

import YAML from 'yaml';

import { MORIED_SCALARS, columnOf } from '@/frontmatter';
import { frontmatterSpan } from '@/frontmatter-place';
import { parseWallClock } from '@/recurrence';

/// A change that puts an example in a note, and what of it to select, for its reader to type over.
export interface Insertion {
    at: number;
    insert: string;
    select: { from: number; to: number };
}

const FIELD = /\$\{([^}]*)\}/;

/// An example as it reads in a note, with `unit` for each level of indentation.
export function plainText(body: string, unit = '  '): string {
    return body.replace(new RegExp(FIELD, 'g'), '$1').replace(/\t/g, unit);
}

/// Where in the note `body`, keys for the mapping at `path`, goes: after what that mapping holds,
/// with whatever of it is not there yet written around it. Or why it cannot go in.
export function insertionOf(text: string, path: readonly string[], body: string, unit = '  '): Insertion | { refusal: string } {
    const span = frontmatterSpan(text);
    if (span?.closed === false) {
        // Every reader takes the note for one without frontmatter, whatever is put there.
        return { refusal: 'The frontmatter has no --- line to end it.' };
    }
    const place = placeFor(span === null ? '' : text.slice(span.from, span.to), path, body, unit);
    if ('refusal' in place) {
        return place;
    }
    const lines = [
        ...place.missing.map((key, level) => unit.repeat(level) + `${key}:`),
        ...body.replace(/\t/g, unit).split('\n').map((line) => unit.repeat(place.missing.length) + line),
    ];
    const block = lines.map((line) => ' '.repeat(place.column) + line).join('\n');
    const at = span === null ? 0 : span.from + place.at;
    // A line of its own, whether there is one before it that ends or not.
    const [before, after] = span === null
        ? ['---\n', text === '' || /^\r?\n/.test(text) ? '\n---\n' : '\n---\n\n']
        : at === 0 || text[at - 1] === '\n' ? ['', '\n'] : ['\n', ''];
    const written = before + block + after;
    const field = FIELD.exec(written);
    const from = at + (field?.index ?? before.length + block.length);
    return { at, insert: written.replace(new RegExp(FIELD, 'g'), '$1'), select: { from, to: from + (field?.[1].length ?? 0) } };
}

// The frontmatter last read. The panel places each of its examples in the same one, at every key
// typed, and reading it is most of the work.
let last: { source: string; document: YAML.Document.Parsed } | null = null;

function documentOf(source: string): YAML.Document.Parsed {
    if (last?.source !== source) {
        last = { source, document: YAML.parseDocument(source, MORIED_SCALARS) };
    }
    return last.document;
}

function placeFor(source: string, path: readonly string[], body: string, unit: string): { at: number; column: number; missing: readonly string[] } | { refusal: string } {
    const document = documentOf(source);
    if (document.errors.length > 0) {
        return { refusal: 'The frontmatter has a mistake in it that has to be fixed first.' };
    }
    // The end of the last line that says anything, up to `end`, with the spaces it ends in: in a note
    // of Markdown they break the line.
    const endOfLines = (end: number) => {
        const lineEnd = source.indexOf('\n', source.slice(0, end).trimEnd().length);
        return lineEnd === -1 ? source.length : lineEnd;
    };
    let node: unknown = document.contents;
    let column = 0;
    if (node === null || (YAML.isScalar(node) && node.value === null)) {
        // Nothing but comments, if that.
        return { at: endOfLines(source.length), column, missing: path };
    }
    const wanted = [...path, null];
    for (const [level, key] of wanted.entries()) {
        const name = path[level - 1];
        if (YAML.isSeq(node) && name !== undefined) {
            return { refusal: `${name} is a list, so nothing can be added to it by name.` };
        }
        if (!YAML.isMap(node) || node.flow === true) {
            return { refusal: name === undefined ? 'The frontmatter is not a mapping.' : `${name} is not written on lines of its own, so nothing can be added under it.` };
        }
        column = columnOf(source, (node.items[0].key as YAML.Node).range![0]);
        const next = key ?? /^[^:$]+(?=:)/.exec(body)?.[0];
        const pair = node.items.find((item) => YAML.isScalar(item.key) && String(item.key.value) === next);
        if (key === null && pair !== undefined) {
            return { refusal: `${name ?? 'The note'} has ${next} already.` };
        }
        if (key === null && next === 'repeat' && parseWallClock((node.get('start', true) as YAML.Node | undefined)?.toJS(document)) === null) {
            return { refusal: `${name} has no start that a rule could repeat.` };
        }
        if (pair === undefined) {
            return { at: endOfLines(node.range![2]), column, missing: path.slice(level) };
        }
        // A `null` written out is a word on its line, under which nothing goes.
        if (pair.value === null || (YAML.isScalar(pair.value) && pair.value.value === null && !pair.value.source)) {
            // Named, with nothing under it yet: straight after its line.
            const keyEnd = (pair.key as YAML.Scalar).range![1];
            const lineEnd = source.indexOf('\n', keyEnd);
            return { at: endOfLines(lineEnd === -1 ? source.length : lineEnd), column: column + unit.length, missing: path.slice(level + 1) };
        }
        node = pair.value;
    }
    return { refusal: 'There is no place for it.' };
}
