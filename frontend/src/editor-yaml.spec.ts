import { indentSelection, insertNewlineAndIndent } from '@codemirror/commands';
import { markdown } from '@codemirror/lang-markdown';
import { yamlLanguage } from '@codemirror/lang-yaml';
import { ensureSyntaxTree, indentOnInput, indentUnit, syntaxTree } from '@codemirror/language';
import { EditorState, type Extension } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { frontmatterCompletion, withFrontmatter } from '@/editor-frontmatter';
import { yamlFile } from '@/editor-yaml';

// `|` is the cursor, before and after a line is begun there.
function enter(written: string, extensions: Extension, unit = 4): string {
    const anchor = written.indexOf('|');
    let state = EditorState.create({
        doc: written.replace('|', ''),
        selection: { anchor },
        extensions: [extensions, indentUnit.of(' '.repeat(unit))],
    });
    ensureSyntaxTree(state, state.doc.length, 5000);
    insertNewlineAndIndent({ state, dispatch: (transaction) => { state = transaction.state; } });
    const { head } = state.selection.main;
    return `${state.sliceDoc(0, head)}|${state.sliceDoc(head)}`;
}

describe('a line begun in YAML', () => {
    const CASES = [
        ['under a key with no value', 'events:|', 'events:\n    |'],
        ['under one in a mapping', 'a:\n  b:|\n  c: 1', 'a:\n  b:\n      |\n  c: 1'],
        ['under one beside a marker', 'a:\n  - b:|', 'a:\n  - b:\n        |'],
        ['after a value', 'a:\n  b: 1|\n  c: 1', 'a:\n  b: 1\n  |\n  c: 1'],
        ['after a time', 'a:\n  b: 10:00|', 'a:\n  b: 10:00\n  |'],
        ['after the first key of an item', 'a:\n  - b: 1|', 'a:\n  - b: 1\n    |'],
        ['after a list on one line', 'a: [x]|\nb: 1', 'a: [x]\n|\nb: 1'],
        ['in a list on several', 'a: [x,|\n]', 'a: [x,\n    |\n]'],
        ['after a comment that ends with a colon', 'a: 1 # as in:|', 'a: 1 # as in:\n|'],
        ['at the start of a text', 'a: >-|', 'a: >-\n    |'],
        ['in a text, after a line that ends with a colon', 'a: >-\n  Rules:|\n  more', 'a: >-\n  Rules:\n  |\n  more'],
        ['under a key with a hash sign in quotes', '"Lecture #3":|', '"Lecture #3":\n    |'],
        ['under a key with a quotation mark in quotes', "- 'it''s':|", "- 'it''s':\n      |"],
        ['under a key with a comment', 'a:\n  b: # as in|', 'a:\n  b: # as in\n      |'],
        ['under a key with an anchor', 'a: &x|', 'a: &x\n    |'],
        ['under a key with keys below it', 'a:|\n  # one\n  b: 1', 'a:\n  |\n  # one\n  b: 1'],
        ['under a key with a list below it', 'a:|\n- b', 'a:\n|\n- b'],
        ['under a marker with keys below it', 'a:\n  -|\n      b: 1', 'a:\n  -\n      |\n      b: 1'],
        ['under the first key of an item, after a value in quotes', 'a:\n  - b: "c: d"|', 'a:\n  - b: "c: d"\n    |'],
        ['under a key, after a value in quotes over two lines', 'a:\n  b: "c\n    d"|', 'a:\n  b: "c\n    d"\n  |'],
        ['in a text in quotes that is not closed yet', 'a:\n  b: "c\n      d|', 'a:\n  b: "c\n      d\n      |'],
        ['within braces, after a value in quotes', 'a:\n  b: {\n    c: "d"|\n  }', 'a:\n  b: {\n    c: "d"\n      |\n  }'],
        ['within brackets, after a text in quotes', 'a: [\n    "b"|\n]', 'a: [\n    "b"\n    |\n]'],
        ['at the start of a text there already', 'a: >-|\n  one', 'a: >-\n  |\n  one'],
        ['in a text, after a line further in', 'a: >-\n  one\n    two|\n  three', 'a: >-\n  one\n    two\n    |\n  three'],
    ];

    it.each(CASES)('is indented %s, in a file', (_where, yaml, expected) => {
        expect(enter(yaml, yamlFile())).toBe(expected);
    });

    it.each(CASES)('is indented %s, in a note', (_where, yaml, expected) => {
        const inNote = (text: string) => `---\n${text}\n---\n\nText:\n`;
        const extensions = [withFrontmatter(markdown()), frontmatterCompletion(() => undefined)];
        expect(enter(inNote(yaml), extensions)).toBe(inNote(expected));
    });

    it('is not indented for a colon that ends a line of the note\'s text', () => {
        expect(enter('---\na: 1\n---\n\nText:|\n', [withFrontmatter(markdown()), frontmatterCompletion(() => undefined)])).toBe('---\na: 1\n---\n\nText:\n|\n');
    });

    // By fewer columns than a marker and its key take.
    it.each([
        ['a text under a key beside a marker', 'a:\n  - b: >-|', 'a:\n  - b: >-\n      |'],
        ['the same after a blank line', 'a:\n  - b: >-\n      |', 'a:\n  - b: >-\n\n      |'],
        ['a text that is an item', '- - >-|', '- - >-\n    |'],
        ['a text with a comment beside its start', '- a: >- # as in:|', '- a: >- # as in:\n    |'],
    ])('is indented by two columns as part of %s', (_what, yaml, expected) => {
        expect(enter(yaml, yamlFile(), 2)).toBe(expected);
    });
});

describe('a line of YAML that is there already', () => {
    const TEXT = 'a:\n        b: >-\n            {\n              "c": [\n              |\nd:\n- e:\n  - f\n- g: [\n    h,\n    ]\n';
    const IN_NOTE = [withFrontmatter(markdown()), frontmatterCompletion(() => undefined)];
    const PLACES: [string, string, Extension][] = [
        ['a file', TEXT, yamlFile()],
        ['a note', `---\n${TEXT}---\n`, IN_NOTE],
        ['a note whose frontmatter is not closed', `---\n${TEXT}`, IN_NOTE],
    ];

    function opened(written: string, extensions: Extension): EditorState {
        const state = EditorState.create({
            doc: written.replace('|', ''),
            selection: { anchor: written.indexOf('|') },
            extensions: [extensions, indentOnInput()],
        });
        ensureSyntaxTree(state, state.doc.length, 5000);
        return state;
    }

    it.each(PLACES)('is not moved by a command that indents anew, in %s', (_place, written, extensions) => {
        let state = opened(written, extensions);
        state = state.update({ selection: { anchor: 0, head: state.doc.length } }).state;
        indentSelection({ state, dispatch: (transaction) => { state = transaction.state; } });
        expect(state.doc.toString()).toBe(written.replace('|', ''));
    });

    it.each(PLACES)('is not moved by a closing bracket typed on it, in %s', (_place, written, extensions) => {
        const state = opened(written, extensions);
        const { head } = state.selection.main;
        const typed = state.update({ changes: { from: head, insert: ']' }, selection: { anchor: head + 1 }, userEvent: 'input.type' });
        expect(typed.newDoc.toString()).toBe(written.replace('|', ']'));
    });
});

describe('YAML of over 3,000 characters', () => {
    const event = (_: unknown, index: number) => `  Lecture ${index + 10}:\n    start: 2026-12-24 10:00\n    alarms:\n      - -10m\n    note: Room ${index + 10}\n`;
    const YAML = `# In the main building\nevents:\n${Array.from({ length: 60 }, event).join('')}`;
    const PLACES: [string, string, string, Extension][] = [
        ['a file', '', '', yamlFile()],
        ['a note', '---\n', '---\n\n# Lectures\n', withFrontmatter(markdown())],
    ];

    // Where the keys are, and how far what each holds goes.
    function pairs(tree: ReturnType<typeof syntaxTree>, start: number): string[] {
        const found: string[] = [];
        tree.iterate({ enter: ({ name, from, to }) => { if (name === 'Pair') { found.push(`${from - start}-${to - start}`); } } });
        return found;
    }

    it.each(PLACES)('is read right in %s as an editor opens, which stops before its end', (_place, before, after, extensions) => {
        const state = EditorState.create({ doc: before + YAML + after, extensions });
        expect(syntaxTree(state).length).toBeLessThan(state.doc.length);
        expect(pairs(ensureSyntaxTree(state, state.doc.length, 5000)!, before.length)).toEqual(pairs(yamlLanguage.parser.parse(YAML), 0));
    });

    it.each(PLACES)('is read right in %s after an edit', (_place, before, after, extensions) => {
        const read = EditorState.create({ extensions }).update({ changes: { from: 0, insert: before + YAML + after } }).state;
        const at = YAML.indexOf('Room 40') + 'Room 40'.length;
        const edited = read.update({ changes: { from: before.length + at, insert: 'x' } }).state;
        const tree = ensureSyntaxTree(edited, edited.doc.length, 5000)!;
        expect(pairs(tree, before.length)).toEqual(pairs(yamlLanguage.parser.parse(`${YAML.slice(0, at)}x${YAML.slice(at)}`), 0));
    });
});
