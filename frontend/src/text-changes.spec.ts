import { ChangeSet, EditorSelection } from '@codemirror/state';
import { describe, expect, it } from 'vitest';
import { changesBetween, selectionAfter } from './text-changes';

function applied(before: string, after: string): string {
    return changesBetween(before, after).reduceRight(
        (text, { from, to, insert }) => text.slice(0, from) + insert + text.slice(to),
        before,
    );
}

// The text after with `|` where the cursor of the text before goes, or `[` and `]` around what is selected.
function follow(marked: string, after: string): string {
    const before = marked.replace(/[|[\]]/g, '');
    const from = marked.search(/[|[]/);
    const to = marked.includes(']') ? marked.indexOf(']') - 1 : from;
    const changes = ChangeSet.of(changesBetween(before, after), before.length);
    const { main } = selectionAfter(EditorSelection.single(from, to), changes, before);
    return main.empty
        ? `${after.slice(0, main.from)}|${after.slice(main.from)}`
        : `${after.slice(0, main.from)}[${after.slice(main.from, main.to)}]${after.slice(main.to)}`;
}

const TIME = 'created_at: 2026-01-01 09:00:00+09:00\n';

describe('changesBetween', () => {
    it('finds nothing in a text that is the same', () => {
        expect(changesBetween('a\nb\n', 'a\nb\n')).toEqual([]);
        expect(changesBetween('', '')).toEqual([]);
    });

    it('finds a line put in, whole, beside one that begins as it does', () => {
        expect(changesBetween('---\ncategory: x\n---\n', `---\n${TIME}category: x\n---\n`))
            .toEqual([{ from: 4, to: 4, insert: TIME }]);
    });

    it('finds each of the places changed, and not what is between them', () => {
        const before = '---\ntags: [one]\n---\n\n# Plan\n\nBuy bread.\n\nBuy tea.\n\nGo home.\n';
        const after = '---\ntags: [one, two]\n---\n\n# Plan\n\nBuy bread.\n\nBuy green tea.\n\nGo home.\nThe end.\n';
        expect(changesBetween(before, after)).toEqual([
            { from: 14, to: 14, insert: ', two' },
            { from: 45, to: 45, insert: 'green ' },
            { from: 60, to: 60, insert: 'The end.\n' },
        ]);
    });

    it('cuts no character in half', () => {
        // Alike in their first code unit, and then in their second.
        expect(changesBetween('a😀b', 'a😁b')).toEqual([{ from: 1, to: 3, insert: '😁' }]);
        expect(changesBetween('a😀b', 'a🨀b')).toEqual([{ from: 1, to: 3, insert: '🨀' }]);
    });

    it('makes the one text of the other, whatever became of its lines', () => {
        // A generator of its own, so that a failure is the same one the next time.
        let seed = 1;
        const random = (below: number) => {
            seed = (seed * 48271) % 2147483647;
            return seed % below;
        };
        const words = ['', '', 'a', 'b', 'ab', 'ba', 'one', 'two', '😀', '😁', '---'];
        const text = () => Array.from({ length: random(12) }, () => words[random(words.length)]).join('\n');
        for (let i = 0; i < 5000; i += 1) {
            const [before, after] = [text(), text()];
            expect(applied(before, after)).toBe(after);
        }
    });
});

describe('selectionAfter', () => {
    it('keeps a cursor in its line under one put in', () => {
        expect(follow('---\ntags:\n---\n\n# Plan|\n', `---\n${TIME}tags:\n---\n\n# Plan\n`)).toBe(`---\n${TIME}tags:\n---\n\n# Plan|\n`);
        expect(follow('---\n|tags:\n---\n', `---\n${TIME}tags:\n---\n`)).toBe(`---\n${TIME}|tags:\n---\n`);
        expect(follow('|# Plan\n', `---\n${TIME}---\n\n# Plan\n`)).toBe(`---\n${TIME}---\n\n|# Plan\n`);
    });

    it('keeps a cursor before what is added after it', () => {
        expect(follow('Buy bread.|', 'Buy bread.\n\nAnd tea.')).toBe('Buy bread.|\n\nAnd tea.');
        expect(follow('Buy| bread.\n', 'Buy bread and tea.\n')).toBe('Buy| bread and tea.\n');
    });

    it('keeps a cursor between two places that changed', () => {
        expect(follow('a: 1\n\nBuy| bread.\n\nBuy tea.\n', 'a: 1\nb: 2\n\nBuy bread.\n\nBuy green tea.\n'))
            .toBe('a: 1\nb: 2\n\nBuy| bread.\n\nBuy green tea.\n');
    });

    it('keeps what is selected, and no more than that', () => {
        expect(follow('---\n[tags:]\n---\n', `---\n${TIME}tags:\n---\n`)).toBe(`---\n${TIME}[tags:]\n---\n`);
        expect(follow('Buy [bread].\n', 'Buy bread and tea.\n')).toBe('Buy [bread] and tea.\n');
    });

    it('leaves a cursor whose line went where the line was', () => {
        expect(follow('one\ntw|o\nthree\n', 'one\nthree\n')).toBe('one\n|three\n');
    });
});
