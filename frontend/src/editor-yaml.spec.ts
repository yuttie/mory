import { insertNewlineAndIndent } from '@codemirror/commands';
import { markdown } from '@codemirror/lang-markdown';
import { ensureSyntaxTree, indentUnit } from '@codemirror/language';
import { EditorState, type Extension } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { frontmatterCompletion, withFrontmatter } from '@/editor-frontmatter';
import { yamlFile } from '@/editor-yaml';

// `|` is the cursor, before and after a line is begun there.
function enter(written: string, extensions: Extension): string {
    const anchor = written.indexOf('|');
    let state = EditorState.create({
        doc: written.replace('|', ''),
        selection: { anchor },
        extensions: [extensions, indentUnit.of('    ')],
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
});
