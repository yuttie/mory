import { describe, expect, it } from 'vitest';

import { frontmatterSpan, placeAt } from '@/frontmatter-place';

// `|` is the cursor.
function at(written: string) {
    const offset = written.indexOf('|');
    return placeAt(written.replace('|', ''), offset);
}

describe('frontmatterSpan', () => {
    it('is what stands between the fences', () => {
        expect(frontmatterSpan('---\ntags: [a]\n---\n\n# A\n')).toEqual({ from: 4, to: 14, closed: true });
        expect(frontmatterSpan('---\n---\n')).toEqual({ from: 4, to: 4, closed: true });
        expect(frontmatterSpan('---\r\ntags: [a]\r\n---\r\n\r\nBody\r\n')).toEqual({ from: 5, to: 16, closed: true });
    });

    it('is none without a fence on the first line', () => {
        for (const text of ['', '# A\n', '\n---\ntags: [a]\n---\n', '----\n', '---', '--- a\n']) {
            expect(frontmatterSpan(text), JSON.stringify(text)).toBeNull();
        }
    });

    it('is up to the first blank line while it is not closed', () => {
        expect(frontmatterSpan('---\ntags: [a]\n\nBody\n')).toEqual({ from: 4, to: 14, closed: false });
        expect(frontmatterSpan('---\ntags: [a]')).toEqual({ from: 4, to: 13, closed: false });
    });
});

describe('placeAt', () => {
    it('is nowhere outside the frontmatter', () => {
        for (const written of ['|---\ntags: [a]\n---\n', '---\ntags: [a]\n|---\n', '---\ntags: [a]\n---\n|', '---\ntags: [a]\n---\n\nst|', '# A\nst|\n', '---\ntags: [a]\n\nst|']) {
            expect(at(written), written).toBeNull();
        }
    });

    it.each([
        ['a key being typed', '---\nevents:\n  A:\n    start: 2026-12-24\n    re|\n    color: red\n---\n', ['events', 'A'], 'key', 're'],
        ['a line with nothing on it yet', '---\nevents:\n  A:\n    start: 2026-12-24\n    |\n---\n', ['events', 'A'], 'key', ''],
        ['the first key under another', '---\nevents:\n  A:\n    |\n---\n', ['events', 'A'], 'value', ''],
        ['the first line of all', '---\n|\n---\n', [], 'value', ''],
        ['a value', '---\ntask:\n  status:\n    kind: to|\n---\n', ['task', 'status', 'kind'], 'value', 'to'],
        ['a mapping in braces, open', '---\nevents:\n  A:\n    repeat: { |\n---\n', ['events', 'A', 'repeat'], 'key', ''],
        ['a mapping in braces, closed', '---\nevents:\n  A:\n    repeat: { freq: weekly, | }\n---\n', ['events', 'A', 'repeat'], 'key', ''],
        ['a list in brackets', '---\nevents:\n  A:\n    repeat: { byday: [mon, w|] }\n---\n', ['events', 'A', 'repeat', 'byday', 1], 'value', 'w'],
        ['an item of a list on lines', '---\ntags:\n  - a\n  - b|\n---\n', ['tags', 1], 'value', 'b'],
        ['a further key of an item', '---\nevents:\n  A:\n    overrides:\n      - at: 2026-12-31\n        |\n---\n', ['events', 'A', 'overrides', 0], 'key', ''],
        ['a block not yet closed', '---\ntags: [a]\nev|', [], 'key', 'ev'],
        ['below a line that is not whole', '---\nevents:\n  A:\n    start: [\n    |\n---\n', ['events', 'A'], 'key', ''],
    ])('finds %s', (_name, written, path, kind, typed) => {
        expect(at(written)).toMatchObject({ path, at: kind, typed });
    });

    it('is nowhere in a comment, a text of several lines or a line continuing one', () => {
        for (const written of [
            '---\ntags: [a] # st|\n---\n',
            '---\n# st|\ntags: [a]\n---\n',
            '---\nevents:\n  A:\n    note: |-\n      st¦\n---\n',
            '---\nevents:\n  A:\n    start: 2026-12-24\n      st|\n---\n',
        ]) {
            const cursor = written.includes('¦') ? '¦' : '|';
            const offset = written.indexOf(cursor);
            expect(placeAt(written.replace(cursor, ''), offset), written).toBeNull();
        }
    });

    it('spans the whole word the cursor is in', () => {
        const text = '---\nevents:\n  A:\n    repeat: { freq: weekly }\n---\n';
        const start = text.indexOf('weekly');
        expect(placeAt(text, start + 3)).toMatchObject({ from: start, to: start + 6, typed: 'wee' });
    });

    it('spans the inside of a quoted text', () => {
        const text = '---\nevents:\n  A:\n    color: \'#ff8800\'\n---\n';
        const start = text.indexOf('#');
        expect(placeAt(text, start + 2)).toMatchObject({ from: start, to: start + 7, typed: '#f', quote: '\'' });
    });

    it('leaves the lines after an unclosed quote out of what it spans', () => {
        const place = at('---\nevents:\n  A:\n    color: "re|\n    note: a\n---\n');
        expect(place).toMatchObject({ typed: 're', quote: '"' });
        expect(place!.to - place!.from).toBe(2);
    });

    it('tells a value beside its key from the keys below one', () => {
        expect(at('---\nevents:\n  A:\n    repeat: f|\n---\n')).toMatchObject({ besideKey: true });
        expect(at('---\nevents:\n  A:\n    repeat:\n      f|\n---\n')).toMatchObject({ besideKey: false });
        expect(at('---\nevents:\n  A:\n    overrides:\n      - a|\n---\n')).toMatchObject({ besideKey: false, indent: 2 });
    });

    it('knows a key that has its colon', () => {
        expect(at('---\nevents:\n  A:\n    st|art: 2026-12-24\n---\n')).toMatchObject({ hasColon: true, typed: 'st' });
        expect(at('---\nevents:\n  A:\n    st|\n---\n')).toMatchObject({ hasColon: false });
    });

    it('holds the key on the line below one being typed', () => {
        const event = { start: '2026-12-24', end: '+1h' };
        for (const typed of ['|', 're|', 're|\n', 're|\n    # Later']) {
            expect(at(`---\nevents:\n  A:\n    ${typed}\n    start: 2026-12-24\n    end: +1h\n---\n`)!.metadata, typed).toEqual({ events: { A: event } });
        }
        expect(at('---\nev|\n"tags": [a]\n---\n')!.metadata).toEqual({ tags: ['a'] });
        expect(at('---\nevents:\n  A|\n  2026:\n    start: 2026-12-24\n---\n')!.metadata).toEqual({ events: { 2026: { start: '2026-12-24' } } });
    });

    it('holds what the frontmatter says, the text at the cursor aside', () => {
        expect(at('---\ntags: [a]\nevents:\n  A:\n    start: 2026-12-24\n    co|\n---\n')!.metadata)
            .toEqual({ tags: ['a'], events: { A: { start: '2026-12-24' } } });
        expect(at('---\ntask:\n  status:\n    kind: to|do\n---\n')!.metadata)
            .toEqual({ task: { status: { kind: null } } });
    });
});
