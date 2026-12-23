import { describe, expect, it } from 'vitest';

import { insertionOf, plainText } from '@/frontmatter-insertion';

const EVENT = '${New}:\n\tstart: ${2027-01-01}';

// The note with the example in it, what is selected of it between bars.
function inserted(text: string, path: string[], body: string, unit?: string): string {
    const found = insertionOf(text, path, body, unit);
    if ('refusal' in found) {
        return found.refusal;
    }
    const { at, insert, select } = found;
    const written = text.slice(0, at) + insert + text.slice(at);
    return `${written.slice(0, select.from)}|${written.slice(select.from, select.to)}|${written.slice(select.to)}`;
}

describe('insertionOf', () => {
    it('writes the frontmatter around it in a note without any', () => {
        expect(inserted('# A\n', ['events'], EVENT)).toBe('---\nevents:\n  |New|:\n    start: 2027-01-01\n---\n\n# A\n');
        expect(inserted('', [], 'tags:\n\t- ${tag}')).toBe('---\ntags:\n  - |tag|\n---\n');
        expect(inserted('\n# A\n', [], 'tags:\n\t- ${tag}')).toBe('---\ntags:\n  - |tag|\n---\n\n# A\n');
    });

    it('goes after what its mapping holds, and before what follows it', () => {
        expect(inserted('---\ntags: [a]\n---\n# A\n', ['events'], EVENT))
            .toBe('---\ntags: [a]\nevents:\n  |New|:\n    start: 2027-01-01\n---\n# A\n');
        expect(inserted('---\nevents:\n  A:\n    start: 2026-12-01\ntags: [a]\n---\n', ['events'], EVENT))
            .toBe('---\nevents:\n  A:\n    start: 2026-12-01\n  |New|:\n    start: 2027-01-01\ntags: [a]\n---\n');
        expect(inserted('---\nevents:\n  A:\n    start: 2026-12-01\n  B:\n    start: 2026-12-02\n---\n', ['events', 'A'], 'repeat:\n\tfreq: ${daily}'))
            .toBe('---\nevents:\n  A:\n    start: 2026-12-01\n    repeat:\n      freq: |daily|\n  B:\n    start: 2026-12-02\n---\n');
    });

    it('goes under a key written with nothing under it, as a new note has', () => {
        expect(inserted('---\ntags:\nevents:\n---\n\n# A', ['events'], EVENT))
            .toBe('---\ntags:\nevents:\n  |New|:\n    start: 2027-01-01\n---\n\n# A');
        expect(inserted('---\nevents: # none yet\ntags:\n---\n', ['events'], EVENT))
            .toBe('---\nevents: # none yet\n  |New|:\n    start: 2027-01-01\ntags:\n---\n');
    });

    it('goes in frontmatter with nothing in it but a comment, or not at all', () => {
        expect(inserted('---\n---\n', ['events'], EVENT)).toBe('---\nevents:\n  |New|:\n    start: 2027-01-01\n---\n');
        expect(inserted('---\n# Later\n---\n', [], 'tags:\n\t- ${tag}')).toBe('---\n# Later\ntags:\n  - |tag|\n---\n');
    });

    it('lines up with the keys beside it, however far they are indented', () => {
        expect(inserted('---\nevents:\n    A:\n        start: 2026-12-01\n---\n', ['events', 'A'], 'repeat:\n\tfreq: ${daily}', '    '))
            .toBe('---\nevents:\n    A:\n        start: 2026-12-01\n        repeat:\n            freq: |daily|\n---\n');
    });

    it('tells two events apart that moried does, whose names are one number to YAML', () => {
        const written = '---\nevents:\n  007:\n    start: 2026-12-01\n  7:\n    start: 2026-12-02\n---\n';
        expect(inserted(written, ['events', '007'], 'alarms: [${-10m}]')).toBe(written.replace('2026-12-01', '2026-12-01\n    alarms: [|-10m|]'));
        expect(inserted(written, ['events', '7'], 'alarms: [${-10m}]')).toBe(written.replace('2026-12-02', '2026-12-02\n    alarms: [|-10m|]'));
    });

    it('leaves the blank lines and the comments after its mapping where they are', () => {
        expect(inserted('---\nevents:\n  A:\n    start: 2026-12-01\n\n\ntags: [a]\n---\n', ['events'], EVENT))
            .toBe('---\nevents:\n  A:\n    start: 2026-12-01\n  |New|:\n    start: 2027-01-01\n\n\ntags: [a]\n---\n');
    });

    it('leaves the end of the line before it as it is, where two spaces break a line of Markdown', () => {
        const event = '---\nevents:\n  A:\n    start: 2026-12-01\n    note: |\n      one  \n      two  \n';
        expect(inserted(`${event}---\n`, ['events'], EVENT)).toBe(`${event}  |New|:\n    start: 2027-01-01\n---\n`);
        expect(inserted('---\nevents:  \n---\n', ['events'], EVENT)).toBe('---\nevents:  \n  |New|:\n    start: 2027-01-01\n---\n');
    });

    it('is refused where it would not be read as asked, saying why', () => {
        expect(inserted('---\ntags: [a\n---\n', ['events'], EVENT)).toBe('The frontmatter has a mistake in it that has to be fixed first.');
        expect(inserted('---\nwords\n---\n', ['events'], EVENT)).toBe('The frontmatter is not a mapping.');
        expect(inserted('---\ntags: [a]\n---\n', [], 'tags:\n\t- ${tag}')).toBe('The note has tags already.');
        expect(inserted('---\nevents:\n  A:\n    repeat: { freq: daily }\n---\n', ['events', 'A'], 'repeat:\n\tfreq: ${daily}')).toBe('A has repeat already.');
        expect(inserted('---\nevents: { A: { start: 2026-12-01 } }\n---\n', ['events'], EVENT))
            .toBe('events is not written on lines of its own, so nothing can be added under it.');
        // Nothing, but written: what goes below it would be under a word.
        for (const nothing of ['null', '~']) {
            expect(inserted(`---\nevents: ${nothing}\n---\n`, ['events'], EVENT), nothing)
                .toBe('events is not written on lines of its own, so nothing can be added under it.');
        }
    });

    it('is refused in a block that nothing ends, which is no frontmatter yet', () => {
        for (const open of ['---\ntags: [a]\n\n# A\n', '---\n\n# A\n', '---\n']) {
            expect(inserted(open, ['events'], EVENT), open).toBe('The frontmatter has no --- line to end it.');
        }
    });

    it('is refused for a list, which has no place for a name', () => {
        for (const events of ['\n  - start: 2026-12-24', ' [{ start: 2026-12-24 }]']) {
            expect(inserted(`---\nevents:${events}\n---\n`, ['events'], EVENT), events).toBe('events is a list, so nothing can be added to it by name.');
        }
    });

    it('is refused for a rule in an event without a start, which it would repeat', () => {
        const event = (keys: string) => `---\nevents:\n  A:\n    ${keys}\n---\n`;
        for (const keys of ['end: +1h', 'instances:\n      - start: 2026-12-01', 'start: 2026/12/24']) {
            expect(inserted(event(keys), ['events', 'A'], 'repeat:\n\tfreq: ${daily}'), keys).toBe('A has no start that a rule could repeat.');
            expect(inserted(event(keys), ['events', 'A'], 'alarms: [${-10m}]'), keys).toContain('alarms: [|-10m|]');
        }
        const aliased = '---\nevents:\n  A:\n    start: &day 2026-12-01\n  B:\n    start: *day\n---\n';
        expect(inserted(aliased, ['events', 'B'], 'repeat:\n\tfreq: ${daily}')).toContain('freq: |daily|');
    });
});

describe('plainText', () => {
    it('shows an example as it reads in a note', () => {
        expect(plainText('instances:\n\t- start: ${2027-01-01}\n\t  name: ${A}', '    ')).toBe('instances:\n    - start: 2027-01-01\n      name: A');
    });
});
