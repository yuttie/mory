import YAML from 'yaml';
import { describe, expect, it } from 'vitest';

import { helpFor, metadataOf, scopeAt } from '@/frontmatter-help';
import { insertionOf } from '@/frontmatter-insertion';
import { frontmatterProblems } from '@/frontmatter-problems';
import { WITHOUT_STATUS } from '@/metadata-problems';

const present = { zone: 'Asia/Tokyo', today: '2026-12-23', now: '2026-12-23 14:20:05' };
const TASK = '.tasks/00000001-0000-4000-8000-000000000000.md';

const NOTE = `---
tags: [work]
events:
  Weekly:
    start: 2026-12-23 10:00:00+09:00
    repeat:
      freq: weekly
      byday: [wed]
    instances:
      - start: 2026-12-25
---
# Weekly
`;

const scopeIn = (text: string) => scopeAt(text.replace('|', ''), text.indexOf('|'));

function help(marked: string, path = 'a.md') {
    const text = marked.replace('|', '');
    const { scope, key } = scopeIn(marked);
    return helpFor(scope, key, metadataOf(text), path, present);
}

describe('scopeAt', () => {
    it.each([
        ['no cursor to follow', NOTE, [], null],
        ['the text of the note', NOTE.replace('# Weekly', '# We|ekly'), [], null],
        ['a key at the top', NOTE.replace('tags', 'ta|gs'), [], 'tags'],
        ['a tag', NOTE.replace('[work', '[wo|rk'), [], 'tags'],
        ['the end of a line past its value', NOTE.replace('[work]', '[work]|'), [], 'tags'],
        ['an item past its value', NOTE.replace('[wed]', '[wed] |'), ['events', 'Weekly', 'repeat'], 'byday'],
        ['an event\'s name', NOTE.replace('Weekly:', 'Week|ly:'), ['events'], 'Weekly'],
        ['a key of an event', NOTE.replace('start', 'sta|rt'), ['events', 'Weekly'], 'start'],
        ['a value of an event', NOTE.replace('2026-12-23', '2026-|12-23'), ['events', 'Weekly'], 'start'],
        ['a weekday of a rule', NOTE.replace('[wed', '[we|d'), ['events', 'Weekly', 'repeat'], 'byday'],
        ['the end of a line that ends with its key', NOTE.replace('repeat:', 'repeat:|'), ['events', 'Weekly'], 'repeat'],
        ['a colon with a value after it', NOTE.replace('start:', 'start:|'), ['events', 'Weekly'], 'start'],
        ['the colon of the last key', NOTE.replace('- start:', '- start:|'), ['events', 'Weekly', 'instances', 0], 'start'],
        ['the start of an indented line', NOTE.replace('      byday', '|      byday'), ['events', 'Weekly', 'repeat'], 'byday'],
        ['the middle of an indentation', NOTE.replace('    repeat', '  |  repeat'), ['events', 'Weekly'], 'repeat'],
        ['an item before its dash', NOTE.replace('      - start', '  |    - start'), ['events', 'Weekly', 'instances', 0], 'start'],
        ['a line with nothing on it yet', NOTE.replace('    repeat', '    |\n    repeat'), ['events', 'Weekly'], ''],
        ['an event named as moried reads it', NOTE.replace('Weekly:', '007:').replace('start', 'sta|rt'), ['events', '007'], 'start'],
        ['a listed occurrence', NOTE.replace('2026-12-25', '2026-|12-25'), ['events', 'Weekly', 'instances', 0], 'start'],
    ])('finds the mapping and the key at %s', (_name, text, scope, key) => {
        expect(text.includes('|') ? scopeIn(text) : scopeAt(text, null)).toEqual({ scope, key });
    });
});

describe('helpFor', () => {
    it('explains the key at the cursor, one with a value as well as one without', () => {
        expect(help(NOTE.replace('start:', 'start|:')).current).toEqual({
            key: 'start',
            required: false,
            description: 'When it starts: a date for a whole day, or a datetime. A rule repeats from here.',
            forms: ['2026-12-24', '2026-12-24 10:00:00+09:00'],
            opens: null,
        });
        expect(help(NOTE.replace('Weekly:', 'Week|ly:')).current).toBeNull();
    });

    it('lists the values a key may have, and shows some where there is no end of them', () => {
        const forms = Object.fromEntries(help(NOTE.replace('freq:', 'freq|:')).keys.map((one) => [one.key, one.forms]));
        expect(forms.freq).toEqual(['daily', 'weekly', 'monthly', 'yearly']);
        expect(forms.byday).toEqual(['[mon, wed]', '[3wed]', '[-1fri]']);
        const event = Object.fromEntries(help(NOTE.replace('start:', 'start|:')).keys.map((one) => [one.key, one.forms]));
        expect(event.color).toHaveLength(4);
        expect(event.finished).toEqual(['true', 'false']);
        expect(event.exclusions).toEqual(['[2026-12-24]']);
        expect(event.location).toEqual([]);
    });

    it('lists every kind of status, whichever a task has', () => {
        const { keys } = help('---\ntask:\n  status:\n    kind: do|ne\n---\n', TASK);
        expect(keys[0].forms).toEqual(['backlog', 'todo', 'in_progress', 'waiting', 'blocked', 'on_hold', 'done', 'canceled']);
        expect(keys.map(({ key }) => key)).toEqual(['kind', 'completed_at', 'completion_note']);
    });

    it('says where the keys under a key are, in the note or in one like it', () => {
        const opens = (text: string) => Object.fromEntries(help(text).keys.filter((one) => one.opens !== null).map((one) => [one.key, one.opens]));
        expect(opens(NOTE)).toEqual({ events: ['events', 'Weekly'], table: ['table'] });
        expect(opens('# A|\n')).toEqual({ events: ['events', '…'], table: ['table'] });
        expect(opens(NOTE.replace('start:', 'start|:'))).toEqual({
            repeat: ['events', 'Weekly', 'repeat'],
            overrides: ['events', 'Weekly', 'overrides', 0],
            instances: ['events', 'Weekly', 'instances', 0],
            ical: ['events', 'Weekly', 'ical'],
        });
    });

    it('speaks of a task only to a note in the task tree', () => {
        expect(help('# A|\n').keys.map(({ key }) => key)).toEqual(['tags', 'events', 'table']);
        expect(help('# A|\n', TASK).keys.map(({ key }) => key)).toEqual(['tags', 'events', 'task', 'table']);
        expect(help('# A|\n', TASK).examples.map(({ title }) => title)).toContain('A task');
        expect(help('# A|\n').examples.map(({ title }) => title)).not.toContain('A task');
    });

    it('shows examples for the event the cursor is in', () => {
        expect(help(NOTE.replace('start:', 'start|:')).examples.map(({ title }) => title)).toEqual([
            'every day', 'every week on Wednesday', 'every other week on Wednesday', 'every month on the 23rd',
            'every month on the fourth Wednesday', 'every year on December 23',
            'an alarm 10 minutes before', 'one occurrence left out', 'one occurrence changed',
        ]);
        expect(helpFor(['events', '…'], null, null, 'a.md', present).examples.every(({ into }) => into === null)).toBe(true);
    });

    it('changes, in its example, an occurrence the event does not leave out', () => {
        const { examples } = help('---\nevents:\n  A:\n    start|: 2026-12-23\n    repeat: { freq: daily }\n    exclusions: [2026-12-23]\n---\n');
        expect(examples.find(({ title }) => title === 'one occurrence changed')!.body).toContain('at: ${2026-12-24}');
    });

    // An example that is marked once it is in would teach the mistake.
    it.each([
        ['a note without frontmatter', '# A|\n', 'a.md'],
        ['a new note', '---\ntags:\nevents:\n---\n\n# A|\n', 'a.md'],
        ['a task', '# A|\n', TASK],
        ['an event', '---\nevents:\n  A:\n    start|: 2026-12-23 10:00:00+09:00\n---\n', 'a.md'],
        ['a whole-day event', '---\nevents:\n  A:\n    start|: 2026-12-31\n---\n', 'a.md'],
        ['a table', '---\ntable:\n  fields:\n    Da|te: date\n---\n', 'a.md'],
        ['an event that repeats', '---\nevents:\n  A:\n    start|: 2026-12-23\n    repeat:\n      freq: weekly\n---\n', 'a.md'],
    ])('puts nothing in %s that is then marked', (_name, marked, path) => {
        const text = marked.replace('|', '');
        const examples = help(marked, path).examples;
        const results = examples.flatMap(({ title, body, into }) => {
            const found = insertionOf(text, into!, body);
            // The rules, where there is one.
            if ('refusal' in found) {
                expect(found.refusal).toMatch(/already\.$/);
                return [];
            }
            const written = text.slice(0, found.at) + found.insert + text.slice(found.at);
            expect(() => YAML.parse(written.split('---\n')[1])).not.toThrow();
            return frontmatterProblems(written, { path }, present)
                // Said of a note in the task tree until its task is in it, whatever else is.
                .filter(({ message }) => title === 'A task' || !message.endsWith(WITHOUT_STATUS))
                .map(({ message }) => `${title}: ${message}`);
        });
        expect(examples.length).toBeGreaterThan(2);
        expect(results).toEqual([]);
    });
});
