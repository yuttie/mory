import { describe, expect, it } from 'vitest';
import YAML from 'yaml';

import { completionsAt, type FrontmatterContext } from '@/frontmatter-completion';
import type { Present } from '@/present';
import { metadataProblems } from '@/metadata-problems';

const present: Present = { zone: 'Asia/Tokyo', today: '2026-12-23', now: '2026-12-23 14:20:05' };
const context: FrontmatterContext = {
    path: 'notes/a.md',
    tags: ['work', 'a: b', '2026', '日記'],
    categories: new Map([['meeting', { name: '[MTG] {{name}}' }], ['meeting/1on1', {}]]),
    tables: ['item.csv', 'notes/load.csv'],
};
const task = { ...context, path: '.tasks/00000001-0000-4000-8000-000000000000.md' };

// `|` is the cursor.
function complete(written: string, asked = false, within = context) {
    return completionsAt(written.replace('|', ''), written.indexOf('|'), asked, within, present);
}

function labels(written: string, asked = false, within = context): string[] {
    return complete(written, asked, within)?.options.map(({ label }) => label) ?? [];
}

const inEvent = (lines: string) => `---\nevents:\n  A:\n    start: 2026-12-23 10:00:00+09:00\n${lines}---\n`;

describe('completionsAt, where', () => {
    it('offers nothing outside the frontmatter, asked or not', () => {
        for (const written of ['# st|\n', '<d|\n', '---\ntags: [a]\n---\n\nev|\n', '---\ntags: [a]\n---\n\n<|\n', '---\ntags: [a]\n---|\n', 'tags: |\n', '---\ntags: [a]\n\ne|']) {
            expect(complete(written), written).toBeNull();
            expect(complete(written, true), written).toBeNull();
        }
    });

    it('offers the frontmatter itself for the fence that opens a note, and for no other rule', () => {
        expect(complete('---|')).toMatchObject({ from: 0, to: 3, options: [{ insert: '---\n${}\n---\n', goesOn: true }] });
        for (const written of ['--|', '# A\n\n---|', '---|\ntags: [a]\n---\n']) {
            expect(complete(written), written).toBeNull();
        }
    });

    // What is offered is written over the word at the cursor, and none of these is one.
    it.each([
        ['in front of the indentation of a key', '---\nevents:\n  A:\n  |  start: 2026-12-24\n---\n'],
        ['in front of an item', '---\ntags:\n|- a\n---\n'],
        ['in front of a mapping in braces', '---\nevents: { A: |{ start: 2026-12-24 } }\n---\n'],
        ['in front of a list in brackets', inEvent('    alarms: |[-10m]\n')],
        ['in front of a text in quotes', '---\nevents:\n  A:\n    |"start": 2026-12-24\n---\n'],
        ['in front of an anchor', '---\nevents:\n  A: |&a\n    start: 2026-12-24\n---\n'],
        ['in front of the bracket that ends a list', '---\ntags: [\n  a,\n|]\n---\n'],
        ['in front of the brace that ends a mapping', '---\nevents: {\n  A: { start: 2026-12-24 },\n|}\n---\n'],
        ['further in front of an item', inEvent('    exclusions:\n     | - 2026-12-24\n')],
        ['further in front of a list in brackets', inEvent('    alarms: | [-10m]\n')],
        ['in front of a key marked as one', '---\n|? tags\n: [a]\n---\n'],
        ['in front of a comment', inEvent('    |# Later\n')],
        ['after a key in quotes', '---\nevents: { "A"|: { start: 2026-12-24 } }\n---\n'],
        ['between two keys in braces', inEvent('    repeat: { freq: weekly, | byday: [wed] }\n')],
        ['beside a key with keys below it', '---\nevents:\n  A: |\n    start: 2026-12-24\n---\n'],
        ['beside a key with items below it', inEvent('    alarms: |\n      - -10m\n')],
        ['above lines that are further in', '---\nevents:\n  A:\n    start: 2026-12-24\n|\n  B:\n    start: 2026-12-25\n---\n'],
        ['above the items of a key', inEvent('    repeat:\n      freq: weekly\n      byday:\n      |\n      - wed\n')],
        ['at the name of an event', '---\nevents:\n  |A:\n    start: 2026-12-24\n---\n'],
        ['at the name of an event, in quotes', '---\nevents:\n  "|A b":\n    start: 2026-12-24\n---\n'],
        ['within the name of an event', '---\nevents:\n  A| b:\n    start: 2026-12-24\n---\n'],
    ])('offers nothing %s, asked or not', (_name, written) => {
        expect(labels(written, true)).toEqual([]);
        expect(labels(written)).toEqual([]);
    });

    it('waits for a first letter before listing keys, unless asked', () => {
        expect(labels('---\n|\n---\n')).toEqual([]);
        expect(labels('---\n|\n---\n', true)).toEqual(['tags', 'events', 'table']);
        expect(labels('---\ne|\n---\n')).toEqual(['tags', 'events', 'table']);
    });
});

describe('completionsAt, keys', () => {
    it('leaves out those already there, and the ones mory writes itself', () => {
        expect(labels('---\ntags: [a]\n|\n---\n', true)).toEqual(['events', 'table']);
    });

    it('sees the key on the line below, which a key without its colon runs on into', () => {
        const above = (typed: string) => `---\nevents:\n  A:\n    ${typed}\n    start: 2026-12-25 10:00:00+09:00\n    end: +1h\n---\n`;
        expect(labels(above('|'), true)).not.toContain('start');
        expect(labels(above('re|'))).not.toContain('start');
        expect(labels(above('re|'))).toContain('repeat every week on Friday');
    });

    it('offers a task only to a note in the task tree', () => {
        expect(labels('---\n|\n---\n', true, task)).toEqual(['tags', 'events', 'task', 'table']);
    });

    it('offers no older spelling, and puts last a key that needs another first', () => {
        const event = labels('---\nevents:\n  A:\n    |\n---\n', true);
        expect(event).not.toContain('times');
        expect(event.slice(0, 2)).toEqual(['start', 'end']);
        expect(event.slice(-3)).toEqual(['repeat', 'exclusions', 'overrides']);
    });

    it('offers the rules the event\'s own start may repeat by', () => {
        const repeats = complete(inEvent('    re|\n'))!.options.filter(({ label }) => label.startsWith('repeat'));
        expect(repeats.map(({ label }) => label)).toEqual([
            'repeat',
            'repeat every day',
            'repeat every week on Wednesday',
            'repeat every other week on Wednesday',
            'repeat every month on the 23rd',
            'repeat every month on the fourth Wednesday',
            'repeat every year on December 23',
        ]);
        expect(repeats[5].insert).toBe('repeat:\n\tfreq: monthly\n\tbyday: [4wed]');
    });

    it('offers no rule to an event without a start it could repeat', () => {
        for (const keys of ['end: +1h', 'start: soon', 'instances:\n      - start: 2026-12-24']) {
            const repeats = labels(`---\nevents:\n  A:\n    ${keys}\n    re|\n---\n`).filter((label) => label.startsWith('repeat'));
            expect(repeats, keys).toEqual(['repeat']);
        }
    });

    it('offers a rule one bound and not a second', () => {
        expect(labels(inEvent('    repeat:\n      freq: daily\n      |\n'), true)).toContain('until');
        expect(labels(inEvent('    repeat:\n      freq: daily\n      count: 3\n      |\n'), true)).not.toContain('until');
    });

    it('offers the keys of the status\'s own kind', () => {
        expect(labels('---\ntask:\n  status:\n    kind: waiting\n    |\n---\n', true, task)).toEqual(['waiting_for', 'expected_by', 'contact', 'follow_up_at']);
        expect(labels('---\ntask:\n  status:\n    kind: todo\n    |\n---\n', true, task)).toEqual([]);
    });

    it('writes what follows a key as its value is written', () => {
        const inserted = (written: string, key: string) => complete(written, true)!.options.find(({ label }) => label === key)?.insert;
        expect(inserted('---\n|\n---\n', 'tags')).toBe('tags:\n\t- ');
        expect(inserted('---\n|\n---\n', 'events')).toBe('events:\n\t');
        expect(inserted(inEvent('    |\n'), 'end')).toBe('end: ');
        expect(inserted(inEvent('    |\n'), 'alarms')).toBe('alarms: [${}]');
        expect(inserted(inEvent('    |\n'), 'repeat')).toBe('repeat:\n\t');
        expect(inserted(inEvent('    repeat: { freq: weekly, | }\n'), 'byday')).toBe('byday: [${}]');
    });

    it('puts first the keys an item has to have', () => {
        expect(labels(inEvent('    instances:\n      - |\n'), true)[0]).toBe('start');
        expect(labels(inEvent('    instances:\n      - |\n'), true)).not.toContain('at');
        expect(labels(inEvent('    repeat:\n      freq: daily\n    overrides:\n      - |\n'), true)[0]).toBe('at');
    });

    it('writes no second colon', () => {
        expect(complete('---\nev|ents:\n---\n')).toMatchObject({ options: [{ label: 'tags', insert: 'tags', goesOn: false }, { label: 'events', insert: 'events' }, { label: 'table', insert: 'table' }] });
    });

    it('offers whole events where one is to be named, when asked', () => {
        expect(labels('---\nevents:\n  |\n---\n')).toEqual([]);
        const offered = complete('---\nevents:\n  |\n---\n', true)!.options;
        expect(offered[0]).toMatchObject({ label: 'An event at a time', insert: '${New event}:\n\tstart: ${2026-12-23 15:00:00+09:00}\n\tend: ${+1h}' });
        expect(complete('---\nevents:\n  New event:\n    start: 2026-12-24\n  |\n---\n', true)!.options[0].insert).toContain('${New event 2}:');
        expect(labels('---\nevents:\n  Lu|\n---\n')).toEqual([]);
    });
});

describe('completionsAt, values', () => {
    it('offers what the schema lists', () => {
        expect(labels(inEvent('    repeat: { freq: |\n'))).toEqual(['daily', 'weekly', 'monthly', 'yearly']);
        expect(labels('---\ntask:\n  status:\n    kind: |\n---\n', false, task)).toHaveLength(8);
        // The keys of the kind there was are still there as its reader gives the status another.
        for (const held of ['waiting_for: a', 'completed_at: 2026-12-23', 'cancel_reason: a']) {
            expect(labels(`---\ntask:\n  status:\n    kind: |\n    ${held}\n---\n`, false, task), held).toHaveLength(8);
        }
        expect(labels('---\ntask:\n  importance: |\n---\n', false, task)).toEqual(['low', 'medium', 'high']);
        expect(labels(inEvent('    finished: |\n'))).toEqual(['true', 'false']);
    });

    it('is done once a value is whole, so that Enter ends the line, but answers when asked', () => {
        expect(labels(inEvent('    repeat:\n      freq: weekly|\n'))).toEqual([]);
        expect(complete(inEvent('    repeat:\n      freq: weekly|\n'), true)).toMatchObject({ narrows: false, options: { length: 4 } });
    });

    it('offers the categories configured, and says what each is', () => {
        expect(complete(inEvent('    category: |\n'))!.options).toMatchObject([
            { label: 'meeting', detail: '[MTG] {{name}}', insert: 'meeting' },
            { label: 'meeting/1on1' },
        ]);
        expect(complete(inEvent('    category: |\n'), false, { ...context, categories: undefined })).toBeNull();
    });

    it('takes a tag the note has for what moried takes it for', () => {
        const numeric = { ...context, tags: ['007', '0b101'] };
        const offered = (tags: string) => complete(`---\ntags: [${tags}, |]\n---\n`, false, numeric)!.options.map(({ insert }) => insert);
        // Text as it stands, and the number 5 without its quotes.
        expect(offered('007')).toEqual(['\'0b101\'']);
        expect(offered('0b101')).toEqual(['007', '\'0b101\'']);
    });

    it('writes on one line a tag that YAML would rather write on several', () => {
        // A block, which a comment after it would become part of.
        const tags = ['---', '...', '--- a', 'a\nb'];
        for (const written of ['---\ntags:\n  - |\n---\n', '---\ntags: [|]\n---\n']) {
            const inserts = complete(written, false, { ...context, tags })!.options.map(({ insert }) => insert);
            expect(inserts.map((insert) => YAML.parse(`[${insert}]`)[0])).toEqual(tags);
            expect(inserts.filter((insert) => insert.includes('\n'))).toEqual([]);
        }
    });

    it('offers the tags in use that the note does not have, quoted where they would read as something else', () => {
        expect(complete('---\ntags:\n  - work\n  - |\n---\n')!.options.map(({ insert }) => insert)).toEqual(['\'a: b\'', '\'2026\'', '日記']);
        expect(complete('---\ntags: [|]\n---\n')!.options.map(({ insert }) => insert)).toEqual(['work', '\'a: b\'', '\'2026\'', '日記']);
    });

    it('offers dates near the present, narrowed by what is typed', () => {
        expect(labels('---\nevents:\n  A:\n    start: |\n---\n')).toEqual(['2026-12-23', '2026-12-24', '2026-12-23 15:00:00+09:00']);
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-24|\n---\n')).toEqual([]);
        expect(labels('---\nevents:\n  A:\n    start: 2027|\n---\n')).toEqual([]);
        expect(labels('---\ntask:\n  status:\n    kind: done\n    completed_at: |\n---\n', false, task)).toEqual(['2026-12-23 14:20:05+09:00', '2026-12-23']);
        expect(labels(inEvent('    repeat:\n      freq: daily\n      until: |\n'))).toEqual(['2026-12-31', '2027-01-23', '2027-03-23', '2027-12-23']);
    });

    it('takes a date no calendar has for none', () => {
        const start = (typed: string) => labels(`---\nevents:\n  A:\n    start: ${typed}|\n---\n`);
        // Which `Date` in Chrome takes for 2 March.
        expect(start('2026-02-30 10')).toEqual([]);
        expect(start('2026-02-29 10:30')).toEqual([]);
        expect(start('2028-02-29 10')).toEqual(['2028-02-29 10:00:00+09:00']);
        // The rules are then those of an event starting today.
        const rules = labels('---\nevents:\n  A:\n    start: 2026-02-30\n    repeat|\n---\n').filter((label) => label.startsWith('repeat '));
        expect(rules).toContain('repeat every month on the 23rd');
    });

    it('ends no rule before its event starts', () => {
        const until = (start: string) => labels(`---\nevents:\n  A:\n    start: ${start}\n    repeat:\n      freq: daily\n      until: |\n---\n`);
        expect(until('2027-01-23 10:00:00+09:00')).toEqual(['2027-01-23', '2027-03-23', '2027-12-23']);
        expect(until('2028-01-01')).toEqual([]);
        expect(until('')).toHaveLength(4);
    });

    it('finishes a time typed by hand with its seconds and its offset', () => {
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-24 9|\n---\n')).toEqual(['2026-12-24 09:00:00+09:00']);
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-24 18:30|\n---\n')).toEqual(['2026-12-24 18:30:00+09:00']);
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-24 25|\n---\n')).toEqual([]);
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-23\n    end: 2026-12-24 18:30|\n---\n')).toEqual(['2026-12-24 18:30:00+09:00']);
    });

    it('offers the occurrences a rule generates to what adjusts them', () => {
        const rule = '    repeat:\n      freq: weekly\n';
        const exclusions = complete(inEvent(`${rule}    exclusions:\n      - |\n`))!.options;
        expect(exclusions).toHaveLength(50);
        expect(exclusions[0].detail).toBe('Wednesday');
        // In moried's zone, whatever the reader's is: moried rings for the rule there.
        expect(exclusions[0].label).toBe('2026-12-23 10:00:00+09:00');
        // The rest of the year typed, and none already left out.
        const day = labels(inEvent(`${rule}    exclusions:\n      - |\n`))[1];
        expect(labels(inEvent(`${rule}    exclusions:\n      - ${day}\n      - |\n`))).not.toContain(day);
        expect(labels(inEvent(`${rule}    overrides:\n      - at: 2028-03|\n`))).toHaveLength(5);
    });

    it('offers no moment that is no occurrence to what adjusts one', () => {
        const series = (rule: string, adjustment: string) => labels(inEvent(`    repeat: ${rule}\n${adjustment}\n`));
        // The 24th is tomorrow, and a Thursday.
        expect(series('{ freq: weekly }', '    exclusions:\n      - 2026-12-24|')).toEqual([]);
        expect(series('{ freq: weekly }', '    exclusions:\n      - 2026-12-30 1|')).toEqual(['2026-12-30 10:00:00+09:00']);
        expect(series('{ freq: weekly }', '    overrides:\n      - at: 2026-12-30 11|')).toEqual([]);
        // Over before today.
        expect(labels('---\nevents:\n  A:\n    start: 2026-01-01\n    repeat: { freq: daily, count: 3 }\n    exclusions:\n      - |\n---\n')).toEqual([]);
        expect(labels('---\nevents:\n  A:\n    start: 2026-01-01\n    exclusions:\n      - |\n---\n')).toEqual([]);
        // An hour of one digit, as a time is typed anywhere.
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-23 09:00:00+09:00\n    repeat: { freq: daily }\n    exclusions:\n      - 2026-12-30 9|\n---\n')).toEqual(['2026-12-30 09:00:00+09:00']);
    });

    it('offers no occurrence left out or changed already, however it is spelt', () => {
        const adjusted = `    repeat: { freq: daily }\n    exclusions:\n      - 2026-12-24 10:00\n      - 2026-12-25 01:00:00Z\n`;
        const before = (written: string) => labels(inEvent(adjusted + written)).filter((label) => label < '2026-12-28');
        expect(before('      - |\n')).toEqual(['2026-12-23 10:00:00+09:00', '2026-12-26 10:00:00+09:00', '2026-12-27 10:00:00+09:00']);
        expect(before('    overrides:\n      - at: 2026-12-26 10:00\n        name: X\n      - at: |\n')).toEqual(['2026-12-23 10:00:00+09:00', '2026-12-27 10:00:00+09:00']);
    });

    it('offers the occurrences of a rule in another zone at the moments they are', () => {
        const rule = '    repeat: { freq: daily, tz: America/New_York }\n    exclusions:\n      - ';
        // 10:00 in New York, where a day starts fourteen hours later than in Tokyo in winter.
        expect(labels(inEvent(`${rule}|\n`))[0]).toBe('2026-12-24 00:00:00+09:00');
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-31 20:00:00-05:00\n    repeat: { freq: yearly, tz: America/New_York }\n    exclusions:\n      - 2028|\n---\n')).toEqual(['2028-01-01 10:00:00+09:00']);
    });

    it('looks no further ahead than a series may be meant to go', () => {
        const exclusions = (typed: string) => labels(inEvent(`    repeat: { freq: daily }\n    exclusions:\n      - ${typed}|\n`));
        // A year typed wrong, up to which every day would be counted.
        expect(exclusions('2999')).toEqual([]);
        expect(exclusions('9999')).toEqual([]);
        expect(exclusions('2100-01-01')).toEqual(['2100-01-01 10:00:00+09:00']);
    });

    it('offers weekdays, counted where the rule counts them', () => {
        expect(labels(inEvent('    repeat: { freq: weekly, byday: [|] }\n'))).toEqual(['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']);
        expect(labels(inEvent('    repeat: { freq: monthly, byday: [3|] }\n'))).toContain('3wed');
        expect(labels(inEvent('    repeat: { freq: monthly, byday: [-|] }\n'))).toContain('-1fri');
    });

    it('offers an amount its units', () => {
        expect(labels(inEvent('    end: +2|\n')).slice(0, 3)).toEqual(['+2h', '+2m', '+2d']);
        expect(complete(inEvent('    alarms: [-15|]\n'))!.options[0]).toMatchObject({ label: '-15m', detail: '15 minutes before' });
        expect(labels('---\ntask:\n  lead_time: 5|\n---\n', false, task).slice(0, 2)).toEqual(['5d', '5w']);
        expect(labels('---\ntask:\n  estimate: 2|\n---\n', false, task).slice(0, 2)).toEqual(['2h', '2m']);
    });

    it('offers an event only where an event goes', () => {
        expect(labels('---\nevents:\n  |\n---\n', true)).toContain('A whole day');
        for (const list of ['exclusions', 'overrides', 'instances', 'repeat:\n      byday']) {
            expect(labels(inEvent(`    ${list}:\n        |\n`), true), list).toEqual([]);
        }
    });

    it('writes over the text at the cursor and nothing after it', () => {
        const replaced = (written: string, label: string) => {
            const { from, to, options } = complete(written)!;
            expect(options.map((option) => option.label)).toContain(label);
            return written.replace('|', '').slice(from, to);
        };
        expect(replaced(inEvent('    repeat: { freq: weekly, in| byday: [wed] }\n'), 'interval')).toBe('in');
        expect(replaced('---\ntags: [\'wo|, b]\n---\n', 'work')).toBe('wo');
        expect(replaced('---\ntags: ["wo|, b]\nevents:\n  "A":\n---\n', 'work')).toBe('wo');
        expect(replaced('---\ntags: [\'wo|rds \', b]\n---\n', 'work')).toBe('words ');
    });

    it('writes no rule where a quote is open', () => {
        expect(labels('---\nevents:\n  A:\n    start: 2026-12-24\n    "re|"\n---\n').filter((label) => label.startsWith('repeat'))).toEqual(['repeat']);
    });

    it('spells a value for the quotes it is typed in', () => {
        const color = { ...context, tags: ['it\'s', 'a "b"'] };
        expect(complete('---\ntags: [\'|\']\n---\n', false, color)!.options.map(({ insert }) => insert)).toEqual(['it\'\'s', 'a "b"']);
        expect(complete('---\ntags: ["|"]\n---\n', false, color)!.options.map(({ insert }) => insert)).toEqual(['it\'s', 'a \\"b\\"']);
    });
});

// Every place a key may be, each option taken in turn: whatever is offered has to be YAML the schema
// takes, once the values a key asks for are filled in.
describe('completionsAt, together', () => {
    it.each([
        ['an event', inEvent('    |\n')],
        ['a rule', inEvent('    repeat:\n      freq: monthly\n      |\n')],
        ['a rule in braces', inEvent('    repeat: { freq: monthly, | }\n')],
        ['an override', inEvent('    repeat:\n      freq: daily\n    overrides:\n      - at: 2026-12-24 10:00:00+09:00\n        |\n')],
        ['a further key of an instance', inEvent('    instances:\n      - start: 2027-01-01\n        |\n')],
        ['a task', '---\ntask:\n  status:\n    kind: todo\n  |\n---\n'],
        ['a waiting status', '---\ntask:\n  status:\n    kind: waiting\n    waiting_for: a\n    |\n---\n'],
    ])('writes only what the schema takes: %s', (_name, written) => {
        const text = written.replace('|', '');
        const complain: string[] = [];
        // Follows each option on, taking the first offered, until nothing more is.
        const follow = (at: string, offset: number, depth: number, trail: string) => {
            const offered = completionsAt(at, offset, true, task, present);
            // One that needs another key is named so, and is whole only with it.
            const options = depth === 0 ? offered?.options.filter(({ detail }) => !detail?.startsWith('needs')) ?? [] : offered?.options.slice(0, 1) ?? [];
            if (options.length === 0 || depth > 3) {
                const inner = at.split('---\n')[1];
                const document = YAML.parseDocument(inner);
                const problems = document.errors.length > 0 ? [document.errors[0].message] : metadataProblems(document.toJS()).map(({ at: where, message }) => `${where}: ${message}`);
                // A free text is the reader's to write, and is empty until then.
                complain.push(...problems.filter((problem) => !/must be string$/.test(problem)).map((problem) => `${trail}: ${problem}\n${inner}`));
                return;
            }
            for (const option of options) {
                const lineStart = at.lastIndexOf('\n', offered!.from - 1) + 1;
                const base = /^ */.exec(at.slice(lineStart))![0];
                const lines = option.insert.split('\n').map((line, index) => (index === 0 ? line : base + line.replace(/\t/g, '  ')));
                const snippet = lines.join('\n');
                const cursor = snippet.indexOf('${}');
                const plain = snippet.replace('${}', '').replace(/\$\{([^}]*)\}/g, '$1').replace(/\\([{}])/g, '$1');
                const next = at.slice(0, offered!.from) + plain + at.slice(offered!.to);
                const end = offered!.from + (cursor === -1 ? plain.length : cursor);
                if (option.goesOn) {
                    follow(next, end, depth + 1, `${trail} > ${option.label}`);
                }
                else {
                    follow(next, -1, 9, `${trail} > ${option.label}`);
                }
            }
        };
        follow(text, written.indexOf('|'), 0, '');
        expect(complain).toEqual([]);
    });
});

describe('completionsAt, a table', () => {
    const table = (lines: string) => `---\ntable:\n  fields:\n    name: text\n${lines}---\n`;

    it('offers the types a column may have by its name alone', () => {
        const offered = labels(table('    day: |\n'));
        expect(offered).toEqual(expect.arrayContaining(['text', 'number', 'date', 'note', 'image']));
        expect(offered).not.toContain('relation');
    });

    it('offers every type in a mapping, and the keys that go with the one there', () => {
        expect(labels(table('    item: { type: | }\n'))).toEqual(expect.arrayContaining(['text', 'choice', 'relation']));
        expect(labels(table('    item: { type: relation, | }\n'), true)).toEqual(['to', 'required', 'default']);
        expect(labels(table('    price: { type: number, | }\n'), true)).toEqual(['required', 'default', 'unit', 'step']);
        expect(labels(table('    price: { type: |, unit: kg }\n'))).toEqual(expect.arrayContaining(['text', 'choice', 'relation']));
    });

    it('offers the tables there are, as a link in the note names them', () => {
        expect(labels(table('    item: { type: relation, to: | }\n')).slice(0, 2)).toEqual(['/item.csv', 'load.csv']);
    });

    it('offers the columns for the key, and the options for a default', () => {
        // A row is named by a value recorded, never by one worked out.
        expect(labels(table('    twice: =n * 2\n  key: |\n'))).toEqual(['name']);
        expect(labels(table('    slot: { type: choice, options: [am, pm], default: | }\n'))).toEqual(['am', 'pm']);
        expect(labels(table('    slot: { type: choices, options: [am, pm], default: | }\n'))).toEqual(['am', 'pm']);
        expect(labels(table('    slot: { type: choices, default: | }\n'))).toEqual([]);
    });

    // Enter takes the first offer the editor finds the typed letters in, in their order, so one that holds
    // a whole value would be written in its place. A letter alone is looked for at the start.
    it('offers nothing in place of a value that is whole as it stands', () => {
        for (const [field, ...typed] of [
            ['[am, ', '10'],
            ['{ type: choices, options: [', '10'],
            ['{ type: text, default: ', '5', 'no'],
            ['{ type: choice, options: [am, pm], default: ', '5'],
            ['{ type: choices, default: ', '5'],
            ['{ type: relation, to: item.csv, default: ', '5'],
            ['{ type: number, default: ', '0', '2', '15', '25'],
            ['{ type: number, step: ', '2', '15', '25'],
            ['{ type: number, unit: ', 'g', 'm', 'in', 'box'],
            ['{ type: integer, default: ', '0', '2'],
            ['{ type: integer, step: ', '2', '25'],
        ]) {
            for (const value of typed) {
                const found = new RegExp(value.length === 1 ? `^${value}` : [...value].join('.*'));
                expect(labels(table(`    size: ${field}${value}| ${field.startsWith('[') ? ']' : field.endsWith('[') ? '] }' : '}'}\n`))
                    .filter((label) => label !== value && found.test(label)), field + value).toEqual([]);
            }
        }
    });

    it('offers whole columns where one is to be named, when asked', () => {
        expect(labels(table('    |\n'))).toEqual([]);
        expect(labels(table('    |\n'), true)).toContain('A row of another table');
    });

    it('offers what goes with a formula', () => {
        expect(labels(table('    twice: { formula: =n * 2, | }\n'), true)).toEqual(['unit', 'decimals']);
        expect(labels(table('    twice: { formula: =n * 2, u| }\n'))).toEqual(['unit', 'decimals']);
        expect(labels(table('    twice: { unit: g, | }\n'), true)).toEqual(expect.arrayContaining(['formula', 'type']));
        expect(labels(table('    twice: { required: true, | }\n'), true)).not.toContain('formula');
    });

    it('offers the columns of the table in its views and its actions', () => {
        const arranged = (lines: string) => table(`    n: number\n    twice: =n * 2\n${lines}`);
        expect(labels(arranged('  views:\n    a: { | }\n'), true)).toEqual(['group', 'sum', 'sort', 'where', 'columns']);
        expect(labels(arranged('  views:\n    a: { group: | }\n'))).toEqual(['name', 'n', 'twice']);
        // A text adds up to nothing.
        expect(labels(arranged('  views:\n    a: { sum: | }\n'))).toEqual(['n', 'twice']);
        expect(labels(arranged('  views:\n    a: { sum: [n, |] }\n'))).toEqual(['twice']);
        expect(labels(arranged('  views:\n    a: { sort: | }\n'))).toEqual(['name', 'n', 'twice']);
        expect(labels(arranged('  views:\n    a: { sort: { | } }\n'), true)).toEqual(['by', 'descending']);
        expect(labels(arranged('  views:\n    a: { sort: { by: | } }\n'))).toEqual(['name', 'n', 'twice']);
        expect(labels(arranged('  views:\n    a: { sort: { by: n, descending: | } }\n'))).toEqual(['true', 'false']);
        expect(labels(arranged('  views:\n    a: { where: { n: 1, | } }\n'), true)).toEqual(['name', 'twice']);
        // Nothing is written where a value is worked out.
        expect(labels(arranged('  actions:\n    a: { edit: | }\n'))).toEqual(['name', 'n']);
        expect(labels(arranged('  row_actions:\n    a: { set: { | } }\n'), true)).toEqual(['name', 'n']);
        // A row is found by what it records.
        expect(labels(arranged('    memo: note\n  search: [|]\n'))).toEqual(['name', 'n']);
        // The columns of another table are not those of this one.
        expect(labels(arranged('  row_actions:\n    a: { into: item.csv, set: { | } }\n'), true)).toEqual([]);
        // What the row holds, whichever table it is for, in the column of the same name first.
        for (const into of ['', 'into: item.csv, ']) {
            expect(labels(arranged(`  row_actions:\n    a: { ${into}set: { n: | } }\n`))).toEqual(['=n', '=name', '=twice']);
        }
        expect(labels(arranged('  actions:\n    a: { set: { n: | } }\n'))).toEqual([]);
        expect(labels(arranged('  row_actions:\n    a: { into: | }\n')).slice(0, 2)).toEqual(['/item.csv', 'load.csv']);
    });

    it('offers no column for a key anywhere else', () => {
        for (const lines of ['    slot:\n      type: choice\n      options:\n        n|\n', '    slot: { type: number, unit: { | } }\n', '  views:\n    a: { sum: { | } }\n']) {
            expect(labels(table(lines), true), lines).toEqual([]);
        }
    });

    it('writes the name of a column as YAML reads it back', () => {
        const columns = ['size [cm]', 'a: b', '#tag', '{x}', '0x10', 'null', 'it\'s', '"q"', 'a,b', '- a', '日付'];
        const fields = `---\ntable:\n  fields: ${JSON.stringify(Object.fromEntries(columns.map((name) => [name, 'text'])))}\n`;
        const under = {
            'views, in a block': '  views:\n    a:\n      where:\n        |\n',
            'views, in braces': '  views: { a: { where: { | } } }\n',
            'actions, before a colon': '  actions:\n    a: { set: { x|: 1 } }\n',
            'actions, in quotes': '  actions:\n    a: { set: { "x|": 1 } }\n',
            'row actions, in single quotes': '  row_actions:\n    a: { set: { \'x|\': 1 } }\n',
        };
        for (const [place, lines] of Object.entries(under)) {
            const written = `${fields}${lines}---\n`;
            const { from, to, options } = complete(written, true)!;
            expect(options.map(({ label }) => label), place).toEqual(columns);
            for (const { label, insert } of options) {
                const text = written.replace('|', '');
                const { table } = YAML.parse(`${text.slice(0, from)}${insert.replace(/\\([{}])/g, '$1')}${text.slice(to)}`.slice(4, -4));
                const { where, set } = Object.values<Record<string, Record<string, unknown>>>(table.views ?? table.actions ?? table.row_actions)[0];
                expect(Object.keys(where ?? set), `${label} of ${place}`).toEqual([label]);
            }
        }
    });

    it('writes the name of a column as a formula and YAML read it back', () => {
        const columns = ['size [cm]', '日付', '1st', 'on pallet', 'it\'s', 'a: b', 'n_2', 'sum'];
        const written = `---\ntable:\n  fields: ${JSON.stringify(Object.fromEntries([...columns, 'a`b'].map((name) => [name, 'text'])))}\n  row_actions:\n    a: { set: { x: | } }\n---\n`;
        const { from, to, options } = complete(written)!;
        const text = written.replace('|', '');
        const read = options.map(({ insert }) =>
            YAML.parse(`${text.slice(0, from)}${insert.replace(/\\([{}])/g, '$1')}${text.slice(to)}`.slice(4, -4)).table.row_actions.a.set.x);
        expect(read).toEqual(['=`size [cm]`', '=日付', '=`1st`', '=`on pallet`', '=`it\'s`', '=`a: b`', '=n_2', '=sum']);
    });

    it('offers whole views and actions where one is to be named, when asked', () => {
        expect(labels(table('  views:\n    |\n'), true)).toContain('Sums of each day');
        expect(labels(table('  row_actions:\n    |\n'), true)).toEqual(expect.arrayContaining(['One more that shares some of it', 'The row again, today']));
    });
});
