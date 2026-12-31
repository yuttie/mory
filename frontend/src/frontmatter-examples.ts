// Events and rules written out in full, to put in a note and change rather than write from nothing:
// what the editor completes to, and what the panel beside it shows.
//
// Each is made for the day it is asked for, and a rule for the event it is put in, so what is
// inserted is already right about the weekday.

import dayjs from 'dayjs';

import type { EventRepeat } from '@/api';
import { isMapping, valueAt, type MetadataPath } from '@/metadata-shape';
import { type Present, daysAfter, nextHour, presentIn } from '@/present';
import { expandRule, parseWallClock } from '@/recurrence';
import { taskInstant, withOffset } from '@/urgency';

export interface FrontmatterExample {
    title: string;
    /// The keys, for the mapping it goes in. A tab is a level of indentation, and what is in `${}`
    /// is there to be changed.
    body: string;
}

const WEEKDAYS = [['sun', 'Sunday'], ['mon', 'Monday'], ['tue', 'Tuesday'], ['wed', 'Wednesday'], ['thu', 'Thursday'], ['fri', 'Friday'], ['sat', 'Saturday']];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const ORDINALS = ['first', 'second', 'third', 'fourth'];

function numbered(day: number): string {
    const suffix = day % 100 >= 11 && day % 100 <= 13 ? undefined : ['st', 'nd', 'rd'][day % 10 - 1];
    return `${day}${suffix ?? 'th'}`;
}

interface Day {
    weekday: string;
    weekdayName: string;
    /// The weekday counted within its month, `4wed`, or `-1wed` for the last one.
    counted: string;
    countedName: string;
    day: number;
    monthName: string;
}

// What a rule may repeat a date by.
function dayOf(date: string): Day {
    const at = new Date(`${date}T00:00:00Z`);
    const day = at.getUTCDate();
    const [weekday, weekdayName] = WEEKDAYS[at.getUTCDay()];
    // The last rather than the fifth, which most months have none of, wherever it is both.
    const isLast = new Date(at.valueOf() + 7 * 86_400_000).getUTCMonth() !== at.getUTCMonth();
    const nth = Math.ceil(day / 7);
    return {
        weekday,
        weekdayName,
        counted: isLast ? `-1${weekday}` : `${nth}${weekday}`,
        countedName: `${isLast ? 'last' : ORDINALS[nth - 1]} ${weekdayName}`,
        day,
        monthName: MONTHS[at.getUTCMonth()],
    };
}

/// The rules an event starting at `start` may repeat by, or one starting today where it has no
/// start yet. Each body is the `repeat` key whole.
export function ruleExamples(start: unknown, present: Present): FrontmatterExample[] {
    const read = parseWallClock(start);
    const date = read === null ? present.today : (start as string).trim().slice(0, 10);
    // A date no calendar has, as 2026-02-30, starts nothing.
    const day = dayOf(taskInstant(date, present.zone) === undefined ? present.today : date);
    const rule = (title: string, ...lines: string[]) => ({ title, body: ['repeat:', ...lines.map((line) => `\t${line}`)].join('\n') });
    return [
        rule('every day', 'freq: daily'),
        rule(`every week on ${day.weekdayName}`, 'freq: weekly', `byday: [${day.weekday}]`),
        rule(`every other week on ${day.weekdayName}`, 'freq: weekly', 'interval: 2', `byday: [${day.weekday}]`),
        rule(`every month on the ${numbered(day.day)}`, 'freq: monthly', `bymonthday: [${day.day}]`),
        rule(`every month on the ${day.countedName}`, 'freq: monthly', `byday: [${day.counted}]`),
        rule(`every year on ${day.monthName} ${day.day}`, 'freq: yearly'),
    ];
}

/// The kinds of event there are, each whole, under a name no event in `taken` has.
export function eventExamples(present: Present, taken: readonly string[] = []): FrontmatterExample[] {
    let name = 'New event';
    for (let n = 2; taken.includes(name); n++) {
        name = `New event ${n}`;
    }
    const start = nextHour(present);
    const later = (weeks: number) => withOffset(`${daysAfter(start.slice(0, 10), 7 * weeks)} ${start.slice(11, 19)}`, present.zone);
    const event = (title: string, ...lines: string[]) => ({ title, body: [`\${${name}}:`, ...lines.map((line) => `\t${line}`)].join('\n') });
    const [, weekly] = ruleExamples(start, present);
    return [
        event('An event at a time', `start: \${${start}}`, 'end: ${+1h}'),
        event('A whole day', `start: \${${present.today}}`),
        event('Several days', `start: \${${present.today}}`, `end: \${${daysAfter(present.today, 2)}}`),
        event('Every week', `start: \${${start}}`, 'end: ${+1h}', ...weekly.body.split('\n')),
        event('A few dates, listed', 'end: ${+1h}', 'instances:', ...[0, 1].map((weeks) => `\t- start: \${${later(weeks)}}`)),
    ];
}

/// The occurrences an event's rule generates over a span of days, as a note names one, but those the
/// event leaves out already. `zone` is moried's, where a time in a note is read.
export function occurrencesOf(event: unknown, from: string, to: string, zone: string): string[] {
    if (!isMapping(event) || typeof event.start !== 'string') {
        return [];
    }
    const repeat = event.repeat as EventRepeat;
    let generated: string[];
    try {
        generated = expandRule(repeat, event.start, from, to);
    }
    catch {
        // No rule, or one the calendar refuses, which is marked where it is written.
        return [];
    }
    // An occurrence comes on the reader's clock where the rule names a zone, and otherwise on the
    // clock its times are written by, which is moried's wherever the reader is: with the offset of
    // another, moried would find no such occurrence, and go on ringing for it.
    const written = (occurrence: string) => (parseWallClock(occurrence)?.hasTime !== true
        ? occurrence
        : repeat.tz ? withOffset(presentIn(zone, dayjs(occurrence).valueOf()).now, zone)
            : withOffset(occurrence.length === 16 ? `${occurrence}:00` : occurrence, zone));
    // By instant, since one may be spelt without its offset.
    const excluded = new Set(Array.isArray(event.exclusions) ? event.exclusions.map((exclusion) => taskInstant(exclusion, zone)) : []);
    return generated.map(written).filter((occurrence) => !excluded.has(taskInstant(occurrence, zone)));
}

// One of what a table names, whole, under a name none in `taken` has.
function namedExample(taken: readonly string[]) {
    return (title: string, name: string, written: string): FrontmatterExample => {
        let free = name;
        for (let n = 2; taken.includes(free); n++) {
            free = `${name} ${n}`;
        }
        return { title, body: `\${${free}}: ${written}` };
    };
}

/// What may be written under `key` of a table that holds `taken` already.
export function tableExamplesAt(key: string, taken: readonly string[]): FrontmatterExample[] {
    const example = namedExample(taken);
    switch (key) {
        case 'fields':
            return fieldExamples(taken);
        case 'views':
            return [
                example('Sums of each day', 'Daily', '{ group: ${Date}, sum: [${Amount}], sort: { by: ${Date}, descending: true } }'),
                example('The last days alone', 'Lately', '{ where: { ${Date}: last ${10}d } }'),
            ];
        case 'actions':
            return [example('A row with some of it filled in', 'Online', '{ set: { ${Date}: =today, ${Shop}: ${online} }, edit: [${Item, Amount}] }')];
        case 'row_actions':
            return [
                example('One more that shares some of it', 'Another', '{ set: { ${Date}: =${Date}, ${Shop}: =${Shop} }, edit: [${Item, Amount}] }'),
                example('The next one of a kind', 'Next', '{ set: { ${Depot}: =${Depot}, ${Trip}: =${Trip} + 1, ${Weight}: =${Weight} }, edit: [${Weight}, ${Boxes}] }'),
                example('The row again, today', 'Again today', '{ set: { ${Date}: =today, ${Item}: =${Item}, ${Amount}: =${Amount} } }'),
                example('A row of another table that names it', 'Add to purchases', '{ into: ${purchases.csv}, set: { ${Date}: =today, ${Item}: =${Name} }, edit: [${Amount}] }'),
            ];
        default:
            return [];
    }
}

/// The kinds of column a table has, each whole, under a name no field in `taken` has.
export function fieldExamples(taken: readonly string[] = []): FrontmatterExample[] {
    const field = namedExample(taken);
    return [
        field('Text', 'Memo', '{ type: text, multiline: true }'),
        field('A number with a unit', 'Weight', '{ type: number, unit: ${kg}, step: ${0.5} }'),
        field('The day it is added', 'Date', '{ type: date, required: true, default: =today }'),
        field('One of a few values', 'Shop', '[${market, online}]'),
        field('Any of a few values', 'Tags', '{ type: choices, options: [${home, work}] }'),
        field('A row of another table', 'Item', '{ type: relation, to: ${item.csv} }'),
        field('Yes or no', 'Done', 'checkbox'),
        field('A number worked out', 'Total', '=${Weight} * ${Boxes}'),
        field('A note of its own', 'Note', 'note'),
        field('An image', 'Photo', 'image'),
    ];
}

/// A table whole, as the `table` key of a note.
export const TABLE_EXAMPLE: FrontmatterExample = {
    title: 'A table',
    body: 'table:\n\tfields:\n\t\tDate: { type: date, required: true, default: =today }\n\t\tName: text\n\t\tAmount: { type: number, unit: ${kg} }',
};

/// What may be said of an event once it is there: when it rings and, of one that repeats, that its
/// next occurrence is off, or is called something else.
export function occurrenceExamples(event: unknown, { today, zone }: Present): FrontmatterExample[] {
    const [next] = occurrencesOf(event, today, daysAfter(today, 731), zone);
    return [
        { title: 'an alarm 10 minutes before', body: 'alarms: [${-10m}]' },
        ...(next === undefined
            ? []
            : [
                { title: 'one occurrence left out', body: `exclusions:\n\t- \${${next}}` },
                { title: 'one occurrence changed', body: `overrides:\n\t- at: \${${next}}\n\t  name: \${Another name}` },
            ]),
    ];
}

/// The names of the events a note declares.
export function eventNames(metadata: unknown): string[] {
    const events = valueAt(['events'], metadata);
    return isMapping(events) ? Object.keys(events) : [];
}

/// The event a place is in, by its path, or `null` outside one.
export function eventPathOf(path: MetadataPath): [string, string] | null {
    return path[0] === 'events' && typeof path[1] === 'string' ? ['events', path[1]] : null;
}
