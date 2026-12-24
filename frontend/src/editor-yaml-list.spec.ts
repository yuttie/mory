import { yamlFrontmatter } from '@codemirror/lang-yaml';
import { markdown } from '@codemirror/lang-markdown';
import { EditorSelection, EditorState } from '@codemirror/state';
import { describe, expect, it } from 'vitest';

import { continueYamlList } from '@/editor-yaml-list';

// `|` is the cursor, before and after. `null` where Enter is left to the bindings after this one.
function enter(written: string): string | null {
    const anchor = written.indexOf('|');
    let state = EditorState.create({
        doc: written.replace('|', ''),
        selection: { anchor },
        extensions: yamlFrontmatter({ content: markdown() }),
    });
    const isTaken = continueYamlList({ state, dispatch: (transaction) => { state = transaction.state; } });
    const { head } = state.selection.main;
    return isTaken ? `${state.sliceDoc(0, head)}|${state.sliceDoc(head)}` : null;
}

const inNote = (yaml: string) => `---\n${yaml}\n---\n\n# A\n`;

describe('continueYamlList', () => {
    it.each([
        ['an item', 'tags:\n  - work|', 'tags:\n  - work\n  - |'],
        ['one at the column of its key', 'tags:\n- work|', 'tags:\n- work\n- |'],
        ['one with items after it', 'tags:\n  - work|\n  - home', 'tags:\n  - work\n  - |\n  - home'],
        ['one with blanks after it', 'tags:\n  - work |', 'tags:\n  - work\n  - |'],
        ['one of two words, between them', 'tags:\n  - work| home', 'tags:\n  - work\n  - |home'],
        ['a time', 'exclusions:\n  - 2026-12-23 10:00:00+09:00|', 'exclusions:\n  - 2026-12-23 10:00:00+09:00\n  - |'],
        ['an alarm', 'alarms:\n  - -10m|', 'alarms:\n  - -10m\n  - |'],
        ['one in quotes', 'tags:\n  - "a: b"|', 'tags:\n  - "a: b"\n  - |'],
        ['one in braces', 'overrides:\n  - {at: 2026-12-23}|', 'overrides:\n  - {at: 2026-12-23}\n  - |'],
        ['one with a comment', 'tags:\n  - work # paid|', 'tags:\n  - work # paid\n  - |'],
        ['one with wider space after its marker', 'tags:\n  -   work|', 'tags:\n  -   work\n  -   |'],
        ['one of a text in lines', 'note: >-\n  - bring: this|', 'note: >-\n  - bring: this\n  - |'],
        ['one of a list in a list', 'a:\n  - - b|', 'a:\n  - - b\n    - |'],
    ])('starts the next item after %s', (_what, yaml, expected) => {
        expect(enter(inNote(yaml))).toBe(inNote(expected));
    });

    it.each([
        ['under its key', 'tags:\n  - work\n  - |', 'tags:\n  - work\n|'],
        ['at the column of its key', 'tags:\n- work\n- |', 'tags:\n- work\n|'],
        ['without a blank after its marker', 'tags:\n  - work\n  -|', 'tags:\n  - work\n|'],
        ['alone', 'events:\n  A:\n    alarms:\n      - |', 'events:\n  A:\n    alarms:\n    |'],
        ['after an item of several keys', 'events:\n  A:\n    instances:\n      - start: 2026-12-23\n        end: +1h\n      - |', 'events:\n  A:\n    instances:\n      - start: 2026-12-23\n        end: +1h\n    |'],
        ['under a key beside a marker', 'instances:\n  - alarms:\n      - -10m\n      - |', 'instances:\n  - alarms:\n      - -10m\n    |'],
        ['after a comment further left', 'events:\n  A:\n    alarms:\n# none\n      - |', 'events:\n  A:\n    alarms:\n# none\n    |'],
        ['of a text in lines', 'note: >-\n  Bring\n  - this\n  - |', 'note: >-\n  Bring\n  - this\n  |'],
        ['in a list in a list, at the column of the other', 'a:\n  - - b\n    - |', 'a:\n  - - b\n  |'],
        ['in a list on the lines under a marker', 'a:\n  - \n    - b\n    - |', 'a:\n  - \n    - b\n  |'],
        ['the first of a list in a list, whose marker stays', 'a:\n  - - |', 'a:\n  - |'],
        ['with an item after it', 'tags:\n  - work\n  - |\n  - home', 'tags:\n  - work\n|\n  - home'],
    ])('ends the list from an item with nothing in it, %s', (_what, yaml, expected) => {
        expect(enter(inNote(yaml))).toBe(inNote(expected));
    });

    it.each([
        ['an item of keys', inNote('instances:\n  - start: 2026-12-23|')],
        ['an item of keys, in a list in a list', inNote('a:\n  - - b: 1|')],
        ['a line that is no item', inNote('tags: [work]|')],
        ['the marker itself', inNote('tags:\n  |- work')],
        ['a text in quotes', inNote('tags:\n  - "wo|rk"')],
        ['a line of a text in quotes', inNote('a: "Bring\n  - this"|')],
        ['a line of a text in quotes with nothing after its dash', inNote('a: "Bring\n  - |\n  this"')],
        ['an item with a text in lines', inNote('a:\n  - >-|')],
        ['an item with a text in lines, and the text', inNote('a:\n  - >-|\n    Bring this')],
        ['a marker with its keys below', inNote('instances:\n  -|\n    start: 2026-12-23')],
        ['a marker with a comment, and its keys below', inNote('instances:\n  - # first|\n    start: 2026-12-23')],
        ['a marker with its keys further below', inNote('instances:\n  - |\n\n# first\n    start: 2026-12-23\n  - start: 2026-12-24')],
        ['what is in brackets', inNote('a:\n  - [b,| c]')],
        ['the text of the note', '---\ntags: [work]\n---\n\n- one|\n'],
        ['a note without frontmatter', '- one|\n'],
    ])('leaves %s to the other bindings', (_what, written) => {
        expect(enter(written)).toBeNull();
    });

    it('leaves a locked editor, a selection and several cursors to the other bindings', () => {
        const given = (selection: EditorSelection, isLocked = false) => continueYamlList({
            state: EditorState.create({
                doc: inNote('tags:\n  - work\n  - home'),
                selection,
                extensions: [yamlFrontmatter({ content: markdown() }), EditorState.readOnly.of(isLocked), EditorState.allowMultipleSelections.of(true)],
            }),
            dispatch: () => {},
        });
        const [work, home] = [18, 27];
        expect(given(EditorSelection.single(work))).toBe(true);
        expect(given(EditorSelection.single(work), true)).toBe(false);
        expect(given(EditorSelection.single(work - 4, work))).toBe(false);
        expect(given(EditorSelection.create([EditorSelection.cursor(work), EditorSelection.cursor(home)]))).toBe(false);
    });
});
