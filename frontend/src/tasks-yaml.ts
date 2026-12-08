// Editing one top-level block of `.mory/tasks.yaml` in place. The file is written by hand, comments
// and all, as well as by the web app, and each block the app writes is the only part of it the app
// may change: every other byte is left as it was.

import YAML from 'yaml';

import { columnOf, indentBlock, lineEnding, splice } from '@/frontmatter';

// The file as an edit needs it: the text without its byte-order mark, which goes back where it was,
// the top-level mapping, and what the file means.
export interface TasksYaml {
    bom: string;
    text: string;
    eol: string;
    // Null for a file with nothing in it, or only comments.
    root: YAML.YAMLMap | null;
    value: Record<string, unknown>;
}

/// The file `source`, ready to edit. Throws, saying why, on one this cannot edit: one that is not
/// YAML, not a block mapping, cannot be read as values, or still holds the legacy task data.
export function openTasksYaml(source: string): TasksYaml {
    const bom = source.startsWith('﻿') ? '﻿' : '';
    const text = source.slice(bom.length);
    const doc = YAML.parseDocument(text);
    if (doc.errors.length > 0) {
        throw new Error(`It is not valid YAML: ${doc.errors[0].message}`);
    }
    const root = doc.contents;
    if (root !== null && !(YAML.isMap(root) && !root.flow)) {
        throw new Error('It must be a block mapping.');
    }
    const value = valueOf(doc);
    if (value === undefined) {
        throw new Error('It could not be read.');
    }
    if ('tasks' in value) {
        throw new Error('It still holds legacy task data; move that to tasks-v1.yaml first.');
    }
    return { bom, text, eol: lineEnding(text), root: YAML.isMap(root) ? root : null, value };
}

/// The text with the block `key` written afresh in block style holding `value`, added after the
/// other settings if there is none, or with `value` undefined, removed along with the lines it took
/// and the comments among them, so neither an empty key nor a stray comment is left behind.
export function writeBlock(file: TasksYaml, key: string, value: unknown): string {
    const pairs = file.root?.items ?? [];
    const pair = pairs.find((item) => YAML.isScalar(item.key) && item.key.value === key);
    if (pair === undefined) {
        return value === undefined ? file.text : insertBlock(file, key, value);
    }
    return replacePair(file.text, pair as YAML.Pair<YAML.Scalar, unknown>, key, value, indentStep(file.text, pairs), file.eol);
}

function replacePair(text: string, pair: YAML.Pair<YAML.Scalar, unknown>, key: string, value: unknown, step: number, eol: string): string {
    const from = pair.key.range![0];
    const range = YAML.isNode(pair.value) && pair.value.range ? pair.value.range : null;
    if (value === undefined) {
        const lines = wholeLines(text, from, trimmedEnd(text, from, range ? range[2] : pair.key.range![1]));
        return splice(text, lines.from, lines.to, '');
    }
    const column = columnOf(text, from);
    const written = `${key}:` + eol + indentBlock(YAML.stringify(value, { lineWidth: 0 }), column + step, eol);
    return splice(text, from, trimmedEnd(text, from, range ? range[1] : pair.key.range![1]), written);
}

// A new block, after the other settings and before anything that follows them -- a comment at the
// end, or the `...` that ends the document -- at the settings' own indentation.
function insertBlock(file: TasksYaml, key: string, value: unknown): string {
    const { text, root, eol } = file;
    const pairs = root?.items ?? [];
    const first = pairs[0]?.key;
    const column = YAML.isScalar(first) && first.range ? columnOf(text, first.range[0]) : 0;
    const written = ' '.repeat(column) + `${key}:` + eol
        + indentBlock(YAML.stringify(value, { lineWidth: 0 }), column + indentStep(text, pairs), eol) + eol;
    const at = root?.range ? root.range[1] : text.length;
    const atLineStart = at === 0 || text[at - 1] === '\n';
    return splice(text, at, at, (atLineStart ? '' : eol) + written);
}

// `to`, moved back over the whitespace before it: a block's range runs on through the line break
// after it, a flow one's does not.
export function trimmedEnd(text: string, from: number, to: number): number {
    let end = to;
    while (end > from && /\s/.test(text[end - 1])) {
        end -= 1;
    }
    return end;
}

// The whole lines from `from` to `to`, line break included.
export function wholeLines(text: string, from: number, to: number): { from: number; to: number } {
    const lineEnd = text.indexOf('\n', to);
    return { from: text.lastIndexOf('\n', from - 1) + 1, to: lineEnd === -1 ? text.length : lineEnd + 1 };
}

// The document as values, a document with nothing in it, or only comments, being an empty mapping
// as the readers take it; `undefined` if it cannot be read as values at all, as an alias with
// nothing to refer to cannot.
export function valueOf(doc: YAML.Document.Parsed): Record<string, unknown> | undefined {
    if (doc.errors.length > 0) {
        return undefined;
    }
    try {
        return (doc.toJS() ?? {}) as Record<string, unknown>;
    }
    catch {
        return undefined;
    }
}

export function isMapping(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}

// The author's indentation step, from the first block mapping they nested, or the app's own.
function indentStep(text: string, pairs: YAML.Pair<unknown, unknown>[]): number {
    for (const pair of pairs) {
        if (YAML.isScalar(pair.key) && pair.key.range && YAML.isMap(pair.value) && !pair.value.flow && pair.value.range) {
            return columnOf(text, pair.value.range[0]) - columnOf(text, pair.key.range[0]);
        }
    }
    return 4;
}
