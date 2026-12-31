// What the editor offers at a cursor in a note's frontmatter, and nowhere else in the note: the keys
// and values `metadata-schema.json` takes there, and what the repository and the event itself have
// to say of them -- the tags in use, the categories configured, the occurrences a rule generates.

import dayjs from 'dayjs';
import YAML from 'yaml';

import { describeAlarmText } from '@/alarms';
import { MORIED_SCALARS } from '@/frontmatter';
import { type FrontmatterExample, eventExamples, eventNames, eventPathOf, occurrencesOf, ruleExamples, tableExamplesAt } from '@/frontmatter-examples';
import type { FrontmatterNote } from '@/frontmatter-note';
import { type FrontmatterPlace, frontmatterSpan, placeAt } from '@/frontmatter-place';
import { isComputed, isSummable, unsearchable } from '@/metadata-problems';
import { type MetadataKey, type MetadataShape, isKeyed, isMapping, keysOf, shapesAt, valueAt } from '@/metadata-shape';
import { type Present, daysAfter, nextHour } from '@/present';
import { parseWallClock } from '@/recurrence';
import { isTaskPath } from '@/task-forest';
import TIME_ZONES from '@/time-zones.json';
import { taskInstant, withOffset } from '@/urgency';

/// What of the note and the repository the offers draw on.
export type FrontmatterContext = Pick<FrontmatterNote, 'path' | 'tags' | 'categories' | 'tables'>;

export interface FrontmatterOption {
    label: string;
    detail?: string;
    info?: string;
    kind: 'key' | 'value' | 'example';
    /// What is written, in the syntax of CodeMirror's snippets.
    insert: string;
    /// Whether what comes next is offered straight after.
    goesOn: boolean;
}

export interface FrontmatterCompletion {
    from: number;
    to: number;
    options: FrontmatterOption[];
    /// Whether the options are to be narrowed by what is typed; otherwise they already are.
    narrows: boolean;
}

// A value as text, before it is spelt for where it goes.
interface Value {
    value: unknown;
    detail?: string;
    info?: string;
}

/// What to offer at `offset`, or `null` for nothing. `asked` says the reader asked, rather than
/// typed: the keys are then listed before their first letter.
export function completionsAt(
    text: string,
    offset: number,
    asked: boolean,
    context: FrontmatterContext,
    present: Present,
): FrontmatterCompletion | null {
    const span = frontmatterSpan(text);
    // The fence that opens a note is where its frontmatter is asked for.
    if (offset === 3 && /^---[ \t]*(?:\n|$)/.test(text) && span?.closed !== true) {
        const option: FrontmatterOption = { label: '---', detail: 'frontmatter', kind: 'example', insert: '---\n${}\n---\n', goesOn: true };
        return { from: 0, to: 3, options: [option], narrows: false };
    }
    const place = placeAt(text, offset);
    if (place === null || place.taken) {
        return null;
    }
    const shapes = shapesAt(place.path, place.metadata);
    // A mapping's first key is typed where its value goes, on a line of its own.
    if (place.at === 'key' || (!place.besideKey && !shapes.some(isScalar))) {
        const options = asked || place.typed !== '' ? keysAt(place, shapes, asked, context, present) : [];
        return options.length === 0 ? null : { from: place.from, to: place.to, options, narrows: true };
    }
    const values = valuesAt(place, shapes, context, present);
    // Whole already, so that Enter ends the line rather than write the same again.
    const isWhole = values.some(({ value }) => String(value) === place.typed);
    if (values.length === 0 || (isWhole && !asked)) {
        return null;
    }
    return {
        from: place.from,
        to: place.to,
        options: values.map(({ value, ...said }) => ({ ...said, label: String(value), kind: 'value', insert: escaped(spelt(value, place)), goesOn: false })),
        narrows: !isWhole && !shapes.some(isMoment),
    };
}

const isScalar = ({ schema }: MetadataShape): boolean => schema.type !== 'object' && schema.type !== 'array';
const isMoment = ({ kinds }: MetadataShape): boolean => kinds.includes('moment');

// === Keys ===

function keysAt(place: FrontmatterPlace, shapes: readonly MetadataShape[], asked: boolean, context: FrontmatterContext, present: Present): FrontmatterOption[] {
    const value = valueAt(place.path, place.metadata);
    // An example is written whole, on lines of its own.
    const isWritable = !place.flow && !place.hasColon && place.quote === null;
    // A mapping under names the note gives: nothing to complete, but its reader may want a start.
    if (shapes.length > 0 && !shapes.some(isKeyed)) {
        // What each column holds, by its name: under `where` of a view and `set` of an action.
        if (place.path[0] === 'table' && place.path.length === 4 && (place.path[3] === 'where' || place.path[3] === 'set')) {
            const held = isMapping(value) ? value : {};
            return columnsAt(place).filter((name) => !Object.hasOwn(held, name))
                .map((key) => keyOption({ key, shapes: [], required: false, needs: [] }, place));
        }
        const examples = !asked || !isWritable ? []
            : place.path.join('/') === 'events' ? eventExamples(present, eventNames(place.metadata))
                : place.path[0] === 'table' && place.path.length === 2 ? tableExamplesAt(String(place.path[1]), isMapping(value) ? Object.keys(value) : [])
                    : [];
        return examples.map((example) => exampleOption(example.title, example, place));
    }
    const keys = keysOf(shapes, value)
        .filter(({ key }) => !isMapping(value) || !Object.hasOwn(value, key))
        // Only a note in the task tree is a task, whatever another one says.
        .filter(({ key }) => place.path.length > 0 || key !== 'task' || isTaskPath(context.path))
        // Last, those that mean nothing without another the mapping does not hold.
        .sort((a, b) => Math.sign(a.needs.length) - Math.sign(b.needs.length));
    return keys.flatMap((key) => [
        keyOption(key, place),
        // They say when by the event's own start, as `every week on Wednesday`.
        ...(key.key === 'repeat' && isMapping(value) && parseWallClock(value.start) !== null && isWritable
            ? ruleExamples(value.start, present).map((example) => exampleOption(`repeat ${example.title}`, example, place))
            : []),
    ]);
}

function keyOption({ key, shapes, description, required, needs }: MetadataKey, place: FrontmatterPlace): FrontmatterOption {
    // The name of a column is whatever its note says, as `size [cm]`.
    const written = escaped(spelt(key, place));
    return {
        label: key,
        detail: needs.length > 0 ? `needs ${needs.join(', ')}` : required ? 'required' : undefined,
        info: description,
        kind: 'key',
        insert: place.hasColon || place.quote !== null ? written : indented(written + afterKey(shapes, place.flow), place),
        goesOn: !place.hasColon,
    };
}

// What follows a key, up to where its value is typed.
function afterKey(shapes: readonly MetadataShape[], flow: boolean): string {
    const list = shapes.find(({ schema }) => schema.type === 'array');
    if (list !== undefined) {
        // A list that may be a lone text, or that the schema shows in brackets, is short.
        if (flow || shapes.length > 1 || list.schema.examples !== undefined) {
            return ': [${}]';
        }
        return ':\n\t- ';
    }
    if (shapes.some(({ schema }) => schema.type === 'object')) {
        return flow ? ': { ${} }' : ':\n\t';
    }
    return ': ';
}

function exampleOption(label: string, { body }: FrontmatterExample, place: FrontmatterPlace): FrontmatterOption {
    return { label, kind: 'example', insert: indented(body, place), goesOn: false };
}

// CodeMirror indents what is inserted as its first line is, which for the first key of an item, after
// the item's `- `, is short of where the key stands.
function indented(insert: string, { indent }: FrontmatterPlace): string {
    return insert.replace(/\n(\t*)/g, (_match, tabs: string) => `\n${tabs}${' '.repeat(indent)}`);
}

// === Values ===

function valuesAt(place: FrontmatterPlace, shapes: readonly MetadataShape[], context: FrontmatterContext, present: Present): Value[] {
    // `alarms: -10m` is taken as `alarms: [-10m]` is, so the items of a list are not looked for here.
    const values = shapes.flatMap((shape) => valuesOf(shape, place, context, present));
    const list = place.path.slice(0, -1);
    const held = typeof place.path.at(-1) === 'number' ? valueAt(list, place.metadata) : undefined;
    const passed = new Set<unknown>(Array.isArray(held) ? held : []);
    return values.filter(({ value }) => !passed.has(value) && passed.add(value));
}

function valuesOf({ schema, kinds, description }: MetadataShape, place: FrontmatterPlace, context: FrontmatterContext, present: Present): Value[] {
    if (schema.const !== undefined) {
        return [{ value: schema.const, info: schema.description }];
    }
    if (schema.enum !== undefined) {
        return schema.enum.map((value) => ({ value }));
    }
    if (schema.type === 'boolean') {
        return [{ value: true }, { value: false }];
    }
    if (schema.type === 'object' || schema.type === 'array') {
        return [];
    }
    const { typed } = place;
    if (kinds.includes('moment')) {
        return momentsAt(place, present);
    }
    if (kinds.includes('tag')) {
        return context.tags.map((value) => ({ value }));
    }
    if (kinds.includes('time-zone')) {
        return TIME_ZONES.map((value) => ({ value }));
    }
    if (kinds.includes('event-category')) {
        return [...context.categories ?? []].map(([value, { name, color }]) => ({ value, detail: name ?? color }));
    }
    if (kinds.includes('table-file')) {
        return tableFilesFor(context);
    }
    if (kinds.includes('table-key')) {
        return columnsAt(place).map((value) => ({ value }));
    }
    // What the row an action is taken of holds, first in the column of the same name.
    if (place.path[0] === 'table' && place.path[1] === 'row_actions' && place.path[3] === 'set' && place.path.length === 5) {
        const fields = valueAt(['table', 'fields'], place.metadata);
        const names = isMapping(fields) ? Object.keys(fields).filter((name) => !name.includes('`')) : [];
        const own = String(place.path[4]);
        return [...names.filter((name) => name === own), ...names.filter((name) => name !== own)]
            .map((name) => ({ value: `=${inFormula(name)}`, info: 'What the row it is taken of holds.' }));
    }
    if (kinds.includes('table-default-choice') || kinds.includes('table-default-choices')) {
        const options = valueAt([...place.path.slice(0, -1), 'options'], place.metadata);
        if (Array.isArray(options)) {
            return options.map((value) => ({ value }));
        }
    }
    if (kinds.includes('event-weekday')) {
        return weekdaysAt(place);
    }
    const examples = (schema.examples ?? []).filter((example) => typeof example !== 'object');
    if (kinds.includes('event-alarm')) {
        return [...withUnits(typed, /^[+-]\d+$/, ['m', 'h', 'd', 'w']), ...examples].map((value) => ({ value, detail: describeAlarmText(String(value)) }));
    }
    if (kinds.includes('event-end')) {
        // One written as a moment is completed as any other is.
        return /^\d{4}/.test(typed)
            ? spelledOut(typed, present)
            : [...withUnits(typed, /^\+\d+$/, ['h', 'm', 'd']), ...examples.filter((example) => !/^\d{4}/.test(String(example)))].map((value) => ({ value }));
    }
    // One the pattern takes without a unit is whole as it is, as an option of a table's column.
    const pattern = new RegExp(schema.pattern ?? '');
    const units = pattern.test('1') ? [] : ['d', 'w', 'h', 'm'].filter((unit) => pattern.test(`1${unit}`));
    return [...withUnits(typed, /^\d+$/, units), ...examples].map((value) => ({ value, info: description }));
}

// The columns that may be named where the cursor is: not of a row action into another table, whose
// columns are not known here, nor one worked out where a value is to be written or a row to be named,
// nor one of no numbers where they are to be added up, nor one no row is found by where it is to be.
function columnsAt({ path, metadata }: FrontmatterPlace): string[] {
    const fields = valueAt(['table', 'fields'], metadata);
    const isAction = path[1] === 'actions' || path[1] === 'row_actions';
    if (!isMapping(fields) || (isAction && valueAt([...path.slice(0, 3), 'into'], metadata) != null)) {
        return [];
    }
    const isRecorded = isAction || path[1] === 'key';
    const isSummed = path[1] === 'views' && path[3] === 'sum';
    const isSearched = path[1] === 'search';
    return Object.keys(fields).filter((name) => !(isRecorded && isComputed(fields[name]))
        && !(isSummed && !isSummable(fields[name])) && !(isSearched && unsearchable(fields[name]) !== null));
}

// The name of a column as a formula reads one: `tokens` in `backend/src/tables/formula.rs`.
const inFormula = (name: string): string => (/^[\p{Alphabetic}_][\p{Alphabetic}\p{N}_]*$/u.test(name) ? name : `\`${name}\``);

// The tables a relation may name, each as a link in the note would: by its path from the note's own
// directory where it is under it, and from the repository's root otherwise.
function tableFilesFor({ path, tables }: FrontmatterContext): Value[] {
    const directory = path.slice(0, path.lastIndexOf('/') + 1);
    return tables.map((file) => ({ value: file.startsWith(directory) ? file.slice(directory.length) : `/${file}` }));
}

// An amount typed without its unit, in each unit it may be in.
function withUnits(typed: string, amount: RegExp, units: readonly string[]): string[] {
    return amount.test(typed) ? units.map((unit) => typed + unit) : [];
}

const WEEKDAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];

// The weekdays, and those counted within the month or year where the rule counts them.
function weekdaysAt({ path, typed, metadata }: FrontmatterPlace): Value[] {
    const { freq } = Object(valueAt(path.slice(0, -2), metadata)) as { freq?: unknown };
    const plain = WEEKDAYS.map((value) => ({ value }));
    if (freq !== 'monthly' && freq !== 'yearly') {
        return plain;
    }
    const ordinals = [['1', 'the first'], ['2', 'the second'], ['3', 'the third'], ['4', 'the fourth'], ['-1', 'the last']];
    return [
        ...plain,
        ...ordinals.filter(([ordinal]) => ordinal.startsWith(typed) || typed.startsWith(ordinal))
            .flatMap(([ordinal, detail]) => WEEKDAYS.map((weekday) => ({ value: ordinal + weekday, detail }))),
    ];
}

const monthsAfter = (date: string, months: number): string => dayjs(date).add(months, 'month').format('YYYY-MM-DD');

type Moment = Value & { value: string };

// The day the event a place is in starts on, before which its rule cannot end; empty for none.
function startOf({ path, metadata }: FrontmatterPlace): string {
    const start = valueAt([...eventPathOf(path) ?? [], 'start'], metadata);
    return parseWallClock(start) === null ? '' : (start as string).trim().slice(0, 10);
}

// The dates and datetimes a moment there is likely to be, those beginning as what is typed does.
function momentsAt(place: FrontmatterPlace, present: Present): Moment[] {
    const { path, typed } = place;
    const key = path.findLast((step) => typeof step === 'string');
    if (key === 'at' || key === 'exclusions') {
        // Any other moment is no occurrence to change or to leave out.
        return occurrencesFor(place, present);
    }
    const { today, now, zone } = present;
    const likely = key === 'until'
        ? [
            { value: `${today.slice(0, 4)}-12-31`, detail: 'the end of the year' },
            { value: monthsAfter(today, 1), detail: 'a month from today' },
            { value: monthsAfter(today, 3), detail: 'three months from today' },
            { value: monthsAfter(today, 12), detail: 'a year from today' },
        ].filter(({ value }) => value >= startOf(place))
        : key === 'completed_at' || key === 'canceled_at'
            ? [{ value: withOffset(now, zone), detail: 'now' }, { value: today, detail: 'today' }]
            : [
                { value: today, detail: 'today' },
                { value: daysAfter(today, 1), detail: 'tomorrow' },
                { value: nextHour(present), detail: 'the next hour' },
            ];
    return [
        ...likely.filter(({ value }) => value.startsWith(typed)),
        ...spelledOut(typed, present),
    ];
}

// A datetime typed as far as its hour or its minutes, written as a note writes one: to the second,
// with its offset.
function spelledOut(typed: string, { zone }: Present): Moment[] {
    const parts = /^(\d{4}-\d{2}-\d{2})[ T](\d{1,2})(?::(\d{2}))?(?::(\d{2}))?$/.exec(typed);
    if (parts === null) {
        return [];
    }
    const [, date, hour, minute = '00', second = '00'] = parts;
    const wall = `${date} ${hour.padStart(2, '0')}:${minute}:${second}`;
    // No 30 February, which `Date` takes for 2 March in some browsers.
    return taskInstant(wall, zone) === undefined ? [] : [{ value: withOffset(wall, zone), detail: 'with its offset' }];
}

// Enough to choose from; what is typed brings up those further on.
const MAX_OCCURRENCES = 50;

// How far ahead a year typed is looked at. A rule without an end is walked from its start to there,
// which for a year typed wrong, as 9999, would hold up the typing for seconds.
const MAX_YEARS_AHEAD = 100;

// The occurrences the event's rule generates, which are what an exclusion or an override names: over
// the year from a month ago, or the year typed. Neither one left out already nor, for an override,
// one that another changes, which would undo the other.
function occurrencesFor({ path, typed, metadata }: FrontmatterPlace, present: Present): Moment[] {
    const { today, zone } = present;
    const eventPath = eventPathOf(path);
    const year = /^\d{4}/.exec(typed)?.[0];
    if (eventPath === null || Number(year ?? 0) > Number(today.slice(0, 4)) + MAX_YEARS_AHEAD) {
        return [];
    }
    const event = valueAt(eventPath, metadata);
    // A rule in another zone counts its days there, up to one apart from moried's.
    const [from, to] = year === undefined
        ? [daysAfter(today, -31), daysAfter(today, 365)]
        : [daysAfter(`${year}-01-01`, -1), daysAfter(`${year}-12-31`, 1)];
    const overrides = path.at(-1) === 'at' ? valueAt([...eventPath, 'overrides'], metadata) : undefined;
    const changed = new Set(Array.isArray(overrides) ? overrides.map((override) => taskInstant(Object(override).at, zone)) : []);
    // An hour typed as `9` is `09:00:00` in an occurrence.
    const whole = spelledOut(typed, present)[0]?.value;
    return occurrencesOf(event, from, to, zone)
        .filter((occurrence) => (occurrence.startsWith(typed) || occurrence === whole) && !changed.has(taskInstant(occurrence, zone)))
        .slice(0, MAX_OCCURRENCES)
        .map((value) => ({ value, detail: dayjs(value.slice(0, 10)).format('dddd') }));
}

// === Spelling ===

// A value as YAML, quoted where it would be read as something else: `'#ff8800'` is a comment
// without its quotes, and `017` or `yes, no` may not be the text it says.
function spelt(value: unknown, { quote, flow }: FrontmatterPlace): string {
    if (quote === '"') {
        return JSON.stringify(String(value)).slice(1, -1);
    }
    if (quote === '\'') {
        return String(value).replace(/'/g, '\'\'');
    }
    const document = new YAML.Document(flow ? [value] : value, MORIED_SCALARS);
    if (YAML.isSeq(document.contents)) {
        document.contents.flow = true;
    }
    const written = document.toString({ lineWidth: 0, singleQuote: true, flowCollectionPadding: false }).trimEnd();
    if (written.includes('\n')) {
        // As `---` is, in a block, which a comment further on the line would become part of.
        return JSON.stringify(value);
    }
    return flow ? written.slice(1, -1) : written;
}

// So that no text of the note's is taken for a field of a snippet.
function escaped(text: string): string {
    return text.replace(/[{}]/g, '\\$&');
}
