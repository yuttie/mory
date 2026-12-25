// The schema is compiled at runtime by `metadata-problems.ts`, for the health page, the note view and
// its editor, with an Ajv that is draft-07 with strict mode on, but for a value of either of two types, as a
// choice may be text or a number. Strict mode
// *throws at compile time* on an unknown keyword, so a keyword from a later draft would break all
// three wholesale rather than just misjudge one note. Compiling it here is the guard against that.

import { describe, expect, it } from 'vitest';
import Ajv from 'ajv';

import { parseAlarm } from '@/alarms';
import { estimateMinutes } from '@/estimate';
import { parseEventColor } from '@/event-color';
import { normalizeEndTime } from '@/events';
import metadataSchema from '@/metadata-schema.json';
import { readRule } from '@/recurrence';
import TIME_ZONES from '@/time-zones.json';
import { isWrittenTaskDate, leadTimeDays } from '@/urgency';

import grammar from '../../fixtures/calendar/alarm-grammar.json';

const ajv = new Ajv({ allowUnionTypes: true });
const validate = ajv.compile(metadataSchema);

const ok = (metadata: unknown) => validate(metadata) === true;

type Schema = Record<string, unknown>;

// Every schema in the document, each with where it is.
function schemasIn(value: unknown, at = '#'): [string, Schema][] {
    if (typeof value !== 'object' || value === null) {
        return [];
    }
    return [
        [at, value as Schema],
        ...Object.entries(value).flatMap(([key, item]) => (key === 'examples' ? [] : schemasIn(item, `${at}/${key}`))),
    ];
}

// The editor completes a note's frontmatter from the schema and explains it in its words
// (`metadata-shape.ts`), so a key without them would be offered with nothing said of it.
describe('metadata schema, as the editor reads it', () => {
    it('says what each key is', () => {
        const silent = schemasIn(metadataSchema)
            .filter(([at]) => at.endsWith('/properties'))
            .flatMap(([at, keys]) => Object.entries(keys)
                .filter(([, schema]) => typeof (schema as Schema).description !== 'string')
                .map(([key]) => `${at}/${key}`));
        expect(silent).toEqual([]);
    });

    it('gives only examples it takes itself', () => {
        for (const [at, schema] of schemasIn(metadataSchema)) {
            const { examples, ...rest } = schema;
            if (Array.isArray(examples)) {
                const takes = new Ajv({ allowUnionTypes: true }).compile({ ...rest, definitions: metadataSchema.definitions });
                expect(examples.filter((example) => !takes(example)), at).toEqual([]);
            }
        }
    });

    // The schema takes any text for these, and only their readers know better.
    it('gives only examples their readers read', () => {
        const { definitions } = metadataSchema;
        for (const moment of definitions.moment.examples) {
            expect(isWrittenTaskDate(moment), moment).toBe(true);
        }
        for (const end of definitions['event-end'].examples) {
            expect(typeof normalizeEndTime(end, '2026-12-24 10:00'), end).toBe('string');
        }
        for (const color of definitions['event-color'].oneOf[1].examples ?? []) {
            expect(parseEventColor(color), color).not.toBeNull();
        }
        for (const estimate of definitions.task.properties.estimate.examples) {
            expect(estimateMinutes(estimate), estimate).toBeDefined();
        }
        for (const lead of definitions.task.properties.lead_time.examples) {
            expect(leadTimeDays(lead), lead).toBeDefined();
        }
        for (const alarm of definitions['event-alarm'].examples) {
            expect(parseAlarm(alarm), alarm).toHaveProperty('spec');
        }
        const { interval, byday, bymonthday, bymonth, count } = definitions['event-repeat'].properties;
        const rules = Object.entries({ interval, byday, bymonthday, bymonth, count })
            .flatMap(([key, { examples }]) => examples.map((example) => ({ freq: 'monthly', [key]: example })));
        for (const rule of rules) {
            expect(() => readRule(rule, '2026-12-24'), JSON.stringify(rule)).not.toThrow();
        }
        for (const zone of definitions['time-zone'].examples) {
            expect(TIME_ZONES).toContain(zone);
        }
    });
});

describe('metadata schema, events', () => {
    it('compiles under the same Ajv configuration the editor uses', () => {
        expect(typeof validate).toBe('function');
    });

    it('accepts the shapes that existed before recurrence', () => {
        expect(ok({ events: { A: { start: '2024-05-01 09:00' } } })).toBe(true);
        expect(ok({ events: { A: { start: '2024-05-01 09:00', end: '+1h' } } })).toBe(true);
        expect(ok({ events: { A: { times: [{ start: '2024-05-01 09:00' }] } } })).toBe(true);
        expect(ok({ events: null })).toBe(true);
        expect(ok({})).toBe(true);
    });

    it('accepts a rule with its adjustments', () => {
        expect(ok({
            events: {
                'Rust release': {
                    start: '2015-06-25 10:00:00-07:00',
                    end: '+1h',
                    repeat: {
                        freq: 'weekly',
                        interval: 6,
                        byday: ['thu'],
                        wkst: 'sun',
                        tz: 'America/Los_Angeles',
                        until: '2021-01-01',
                    },
                    exclusions: ['2020-01-30 10:00:00-08:00'],
                    overrides: [{ at: '2015-08-06 10:00:00-07:00', name: 'Rust release: 1.2' }],
                    instances: [{ start: '2016-01-14 09:00:00-08:00', end: '+2h' }],
                    ical: { calendar: 'rust', uid: 'poms@google.com' },
                },
            },
        })).toBe(true);
    });

    it('accepts both readings of "every 3rd Wednesday"', () => {
        const base = { start: '2024-05-01 09:00' };
        expect(ok({ events: { A: { ...base, repeat: { freq: 'monthly', byday: ['3wed'] } } } }))
            .toBe(true);
        expect(ok({
            events: { A: { ...base, repeat: { freq: 'weekly', interval: 3, byday: ['wed'] } } },
        })).toBe(true);
        expect(ok({ events: { A: { ...base, repeat: { freq: 'monthly', byday: ['-1fri'] } } } }))
            .toBe(true);
    });

    // The old `oneOf` could not say this: an instances-only event matched neither branch.
    it('accepts an event that is only a list of occurrences', () => {
        expect(ok({ events: { A: { instances: [{ start: '2024-05-01 09:00' }] } } })).toBe(true);
    });

    // ...and teaching the multiple branch about `instances` made this match *both* branches.
    it('accepts a start and a list of occurrences together', () => {
        expect(ok({
            events: {
                A: {
                    start: '2024-05-01 09:00',
                    repeat: { freq: 'weekly' },
                    instances: [{ start: '2024-06-01 09:00' }],
                },
            },
        })).toBe(true);
    });

    it('rejects an event that names no occurrence at all', () => {
        expect(ok({ events: { A: { color: 'red' } } })).toBe(false);
    });

    it('requires a rule to have a start to count from', () => {
        expect(ok({ events: { A: { instances: [{ start: '2024-05-01 09:00' }],
                                   repeat: { freq: 'weekly' } } } })).toBe(false);
    });

    it('requires adjustments to have a rule to adjust', () => {
        const base = { start: '2024-05-01 09:00' };
        expect(ok({ events: { A: { ...base, exclusions: ['2024-05-08 09:00'] } } })).toBe(false);
        expect(ok({ events: { A: { ...base, overrides: [{ at: '2024-05-08 09:00' }] } } }))
            .toBe(false);
    });

    it('rejects until and count together', () => {
        expect(ok({
            events: { A: { start: '2024-05-01 09:00',
                           repeat: { freq: 'weekly', until: '2025-01-01', count: 5 } } },
        })).toBe(false);
    });

    it('rejects a misspelled rule key, a bad frequency and a bad weekday', () => {
        const at = (repeat: unknown) => ({ events: { A: { start: '2024-05-01 09:00', repeat } } });
        expect(ok(at({ freq: 'weekly', frequency: 'weekly' }))).toBe(false);
        expect(ok(at({ freq: 'fortnightly' }))).toBe(false);
        expect(ok(at({ freq: 'weekly', byday: ['we'] }))).toBe(false);
        expect(ok(at({ freq: 'weekly', interval: 0 }))).toBe(false);
    });

    it('requires an override to say which occurrence it changes', () => {
        expect(ok({
            events: { A: { start: '2024-05-01 09:00', repeat: { freq: 'weekly' },
                           overrides: [{ name: 'no at' }] } },
        })).toBe(false);
    });

    it('requires an imported event to carry the uid it is shadowed by', () => {
        expect(ok({
            events: { A: { start: '2024-05-01 09:00', ical: { calendar: 'work' } } },
        })).toBe(false);
    });

    it('accepts a category by its id, and only as text', () => {
        const at = (category: unknown) => ({ events: { A: { start: '2024-05-01 09:00', category } } });
        expect(ok(at('meeting'))).toBe(true);
        expect(ok(at('meeting/1on1'))).toBe(true);
        expect(ok(at(['meeting']))).toBe(false);
    });
});

describe('metadata schema, alarms', () => {
    const at = (alarms: unknown) => ({ events: { A: { start: '2024-05-01 09:00', alarms } } });

    // What `alarms.rs` and `alarms.ts` read, as far as a pattern can say it: the schema is only the
    // editor's first look, and the parser is what reports the rest. That is `tooFar`, which only a
    // parser can tell.
    const valid = [...grammar.canonical.map(([written]) => written), ...grammar.atTheLimit];
    const invalid = grammar.refused;

    it('accepts offsets and times of day, one alone or in a list', () => {
        for (const alarm of valid) {
            expect(ok(at(alarm)), alarm).toBe(true);
            expect(ok(at([alarm, '-5m'])), alarm).toBe(true);
        }
    });

    it('agrees with the parser on every spelling a corpus builds', () => {
        // Each part is varied where the grammar has an opinion about it. Amounts stay within a
        // year, which is the one thing only the parser can tell.
        const offsets = ['', '+', '-'].flatMap((sign) => ['0', '1', '10', '1.5', '0.5', '52'].flatMap(
            (amount) => ['', ' '].flatMap((gap) => ['m', 'minutes', 'h', 'hour', 's', 'd', 'days', 'w', 'weeks']
                .map((unit) => `${sign}${amount}${gap}${unit}`))));
        const clocks = ['09:00', '23:59', '9:00', '09:0', '24:00', '09:60'];
        const corpus = [
            ...offsets,
            ...clocks,
            ...offsets.flatMap((offset) => clocks.map((clock) => `${offset} ${clock}`)),
        ];
        for (const text of corpus) {
            expect(ok(at(text)), JSON.stringify(text)).toBe('spec' in parseAlarm(text));
        }
    });

    it('accepts a list that is empty, and a value left empty', () => {
        expect(ok(at([]))).toBe(true);
        expect(ok(at(null))).toBe(true);
    });

    it('rejects an alarm that is not one, and anything that is not text', () => {
        for (const alarm of invalid) {
            expect(ok(at(alarm)), JSON.stringify(alarm)).toBe(false);
            expect(ok(at(['-5m', alarm])), JSON.stringify(alarm)).toBe(false);
        }
        for (const alarms of [5, true, {}, [5], [null], [['-5m']], { at: '-5m' }]) {
            expect(ok(at(alarms)), JSON.stringify(alarms)).toBe(false);
        }
    });

    it('accepts alarms on an override and an instance as on the event', () => {
        expect(ok({
            events: {
                A: {
                    start: '2024-05-01 09:00',
                    repeat: { freq: 'weekly' },
                    alarms: ['-10m'],
                    overrides: [{ at: '2024-05-08 09:00', alarms: [] }],
                    instances: [{ start: '2024-05-09 09:00', alarms: '-1h' }],
                },
            },
        })).toBe(true);
        expect(ok({
            events: { A: { instances: [{ start: '2024-05-09 09:00', alarms: ['soon'] }] } },
        })).toBe(false);
    });
});

describe('metadata schema, tasks', () => {
    const task = (status: unknown) => ({
        task: { status },
    });

    it('accepts a backlog status carrying only its kind', () => {
        expect(ok(task({ kind: 'backlog' }))).toBe(true);
        // Like To do, it has nothing to say, so a key left over from another status is an error.
        expect(ok(task({ kind: 'backlog', hold_reason: 'later' }))).toBe(false);
    });

    it('rejects a status kind it does not know', () => {
        expect(ok(task({ kind: 'someday' }))).toBe(false);
    });
});

describe('metadata schema, task alarms', () => {
    const task = (alarms: unknown) => ({
        task: {
            status: { kind: 'todo' },
            due_by: '2024-05-10',
            alarms,
        },
    });

    it('accepts alarms for each of the two dates', () => {
        expect(ok(task({ due_by: ['09:00'], deadline: ['-1d 18:00', '-2h'] }))).toBe(true);
        expect(ok(task({ deadline: '-1h' }))).toBe(true);
        expect(ok(task({ due_by: [], deadline: null }))).toBe(true);
        expect(ok(task({}))).toBe(true);
        expect(ok(task(null))).toBe(true);
    });

    it('rejects an alarm that is not one, a date a task does not have, and a list for both', () => {
        expect(ok(task({ due_by: ['10m'] }))).toBe(false);
        expect(ok(task({ start_at: ['-1h'] }))).toBe(false);
        expect(ok(task(['-1h']))).toBe(false);
        expect(ok(task('-1h'))).toBe(false);
    });
});


describe('metadata schema, task revision', () => {
    const task = (fields: object) => ({ task: { status: { kind: 'todo' }, ...fields } });
    it('accepts unrated and all three named levels', () => {
        expect(ok(task({}))).toBe(true);
        for (const importance of ['low', 'medium', 'high']) {
            expect(ok(task({ importance }))).toBe(true);
        }
        for (const importance of [null, 1, 3, 5, 'urgent']) {
            expect(ok(task({ importance }))).toBe(false);
        }
    });
    it('rejects removed storage fields and validates whole day/week lead times', () => {
        for (const key of ['urgency', 'progress', 'scheduled_dates', 'start_at']) {
            expect(ok(task({ [key]: 3 }))).toBe(false);
        }
        for (const lead_time of ['7d', '2w', '3 days', '0d']) {
            expect(ok(task({ lead_time }))).toBe(true);
        }
        for (const lead_time of ['1.5d', '-7d', '3h']) {
            expect(ok(task({ lead_time }))).toBe(false);
        }
    });
    it('validates an estimate in hours and minutes', () => {
        for (const estimate of ['3h', '90m', '1h 30m', '1h30m', '0m']) {
            expect(ok(task({ estimate }))).toBe(true);
        }
        for (const estimate of ['', 'h', '1.5h', '2d', '30m 1h', 90]) {
            expect(ok(task({ estimate }))).toBe(false);
        }
    });
    it('validates the creation timestamp format', () => {
        expect(ok({ created_at: '2026-10-04 14:05:12+09:00' })).toBe(true);
        expect(ok({ created_at: '2026-10-04' })).toBe(false);
    });
});
