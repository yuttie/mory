import { insertNewlineAndIndent, toggleComment } from '@codemirror/commands';
import { markdown } from '@codemirror/lang-markdown';
import { ensureSyntaxTree } from '@codemirror/language';
import { EditorState, type StateCommand } from '@codemirror/state';
import { type EditorView, keymap } from '@codemirror/view';
import { describe, expect, it } from 'vitest';

import { withFrontmatter } from '@/editor-frontmatter';

// `|` is the cursor, before and after.
function run(command: StateCommand, written: string): string {
    const anchor = written.indexOf('|');
    let state = EditorState.create({
        doc: written.replace('|', ''),
        selection: { anchor },
        extensions: withFrontmatter(markdown()),
    });
    ensureSyntaxTree(state, state.doc.length, 5000);
    command({ state, dispatch: (transaction) => { state = transaction.state; } });
    const { head } = state.selection.main;
    return `${state.sliceDoc(0, head)}|${state.sliceDoc(head)}`;
}

// Its bindings take the state and what to do with a change of it, as commands of the text alone do.
const pressEnter: StateCommand = (target) => target.state.facet(keymap).flat()
    .some(({ key, run: command }) => key === 'Enter' && command?.(target as EditorView));

// Its first line and its last touch no text of its own language on one side.
describe('the text after the frontmatter', () => {
    const FRONTMATTER = '---\ntags: [work]\n---\n';

    it.each([
        ['its last line', '- one\n    code|', '- one\n    code\n    |'],
        ['its first line', '|  one\n', '\n  |one\n'],
        ['a line between', '    code|\n\nend\n', '    code\n    |\n\nend\n'],
    ])('keeps the indent of %s in the line begun after it', (_which, body, expected) => {
        expect(run(insertNewlineAndIndent, FRONTMATTER + body)).toBe(FRONTMATTER + expected);
    });

    it.each([
        ['its last line, empty', 'one\n|', 'one\n|<!--  -->'],
        ['its only line, empty', '|', '|<!--  -->'],
        ['its only line, with something on it', '|one', '|<!-- one -->'],
        ['a line with something on it', 'one|', '<!-- one| -->'],
    ])('is commented as Markdown in %s', (_which, body, expected) => {
        expect(run(toggleComment, FRONTMATTER + body)).toBe(FRONTMATTER + expected);
    });

    it('is not what an empty last line of the frontmatter is commented as', () => {
        expect(run(toggleComment, '---\ntags: [work]\n|')).toBe('---\ntags: [work]\n|');
    });

    it('goes on with its lists as Markdown, and the frontmatter with its own as YAML', () => {
        expect(run(pressEnter, `${FRONTMATTER}1. one|\n`)).toBe(`${FRONTMATTER}1. one\n2. |\n`);
        expect(run(pressEnter, '---\ntags:\n  - work|\n---\n')).toBe('---\ntags:\n  - work\n  - |\n---\n');
    });
});
