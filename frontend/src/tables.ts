// A table as moried gives it, and how the web app lists it. What a cell may hold and what a change
// does are moried's to say (`backend/src/tables.rs`); here a table is only put in order, narrowed and
// drawn, and a row checked for what would certainly be refused before it is sent.

import { daysAfter } from '@/present';
import { taskInstant, withOffset } from '@/urgency';

export type ColumnType = 'text' | 'integer' | 'number' | 'date' | 'datetime' | 'checkbox' | 'choice' | 'choices' | 'relation' | 'url' | 'note' | 'image';

export interface TableColumn {
    name: string;
    type: ColumnType;
    required: boolean;
    options?: string[];
    /// The table a relation names a row of, by its CSV file.
    to?: string;
    unit?: string;
    step?: number;
    multiline?: boolean;
    default?: string;
    /// How moried works the column out, where the file has none of it: nothing is written there.
    formula?: string;
    /// How many decimals a worked-out number is shown with.
    decimals?: number;
    /// Whether the schema has the column; one only the file has is text.
    declared: boolean;
    /// Whether what the schema says of it does not read, so that nothing is written to it.
    unread?: boolean;
}

/// Some of the rows, and how they are listed: `Arrangement` in `backend/src/tables/arrangement.rs`.
export interface TableArrangement {
    name: string;
    group?: string;
    sum: string[];
    sort?: { by: string; descending: boolean };
    where: TableFilter[];
    /// The columns shown, in order: all, where none is named.
    columns: string[];
}

export interface TableFilter {
    column: string;
    any?: string[];
    /// A day no longer ago than this many, today counted as the first.
    last_days?: number;
}

/// What a new row is begun with, for its reader to go over the fields of `edit`: all, where none is
/// named. A column not `set` has its default, or nothing.
export interface TableAction {
    name: string;
    into?: string;
    /// Each a text, the cell of the column `from` in the row the action is taken of, or what a formula
    /// comes to there.
    set: { column: string; text?: string; from?: string; derived?: number }[];
    edit: string[];
}

export interface TableProblem {
    row?: number;
    column?: string;
    message: string;
}

export interface Table {
    /// The note declaring the columns, or `null` for a CSV file without one.
    note: string | null;
    csv: string;
    title: string | null;
    version: string;
    key: string | null;
    /// The columns the search finds a row by, the first naming it there; left out where it finds none.
    search?: string[];
    columns: TableColumn[];
    /// Each row as its cells, in the order of `columns`.
    rows: string[][];
    views: TableArrangement[];
    /// What begins a row from given values, and from a row that is there.
    actions: TableAction[];
    row_actions: TableAction[];
    /// What the row actions set by a formula, each of every row.
    derived?: string[][];
    problems: TableProblem[];
    problem_count: number;
    suggestion?: string;
    /// The CSV files the rows are in, in their order. A moried from before a table had several, and what
    /// the browser kept of one then, name none.
    files?: TableFile[];
}

export interface TableFile {
    csv: string;
    /// What moried calls the rows of this file as they are shown: the same rows, the same tag.
    tag: string;
    /// How many rows it holds.
    count: number;
}

/// The rows of one of a table's files, and what the row actions set by a formula of each.
type FileRows = Pick<Table, 'rows' | 'derived'>;

/// A table as moried gives it to a web app that says which rows it holds: without those, or, by a
/// moried from before that, whole.
export type TableAnswer = Table | (Omit<Table, keyof FileRows | 'files'> & { files: (TableFile & Partial<FileRows>)[] });

/// The tags of the rows held in `table`, for moried to leave them out: of the last files, where there
/// are more than an address has room for, as a change is mostly to the last.
export function tagsHeld(table: Table | null): string[] {
    return (table?.files ?? []).slice(-MAX_TAGS).map((file) => file.tag);
}

// 5 KB of an address, of the 8 KB nginx takes unless it is told otherwise.
const MAX_TAGS = 300;

/// The table `answer` gives, with the rows it leaves out taken from `held`, which was asked with.
export function assembled(answer: TableAnswer, held: Table | null): Table {
    if ('rows' in answer) {
        return answer;
    }
    const known = new Map<string, FileRows>();
    let from = 0;
    for (const { tag, count } of held?.files ?? []) {
        const [start, end] = [from, from + count];
        known.set(tag, { rows: held!.rows.slice(start, end), derived: held!.derived?.map((cells) => cells.slice(start, end)) });
        from = end;
    }
    const parts = answer.files.map(({ csv, tag, rows, derived }): FileRows => {
        const part = rows === undefined ? known.get(tag) : { rows, derived };
        if (part === undefined) {
            throw new Error(`The rows of ${csv} were left out, and are not held.`);
        }
        return part;
    });
    const settings = Math.max(0, ...parts.map((part) => part.derived?.length ?? 0));
    return {
        ...answer,
        files: answer.files.map(({ csv, tag, count }) => ({ csv, tag, count })),
        rows: parts.flatMap((part) => part.rows),
        ...(settings === 0 ? {} : { derived: Array.from({ length: settings }, (_, setting) => parts.flatMap((part) => part.derived?.[setting] ?? [])) }),
    };
}

/// The values of a row by column, as the file has them.
export type RowValues = Record<string, string>;

export type TableChange =
    | { kind: 'add'; values: RowValues }
    | { kind: 'update'; row: number; values: RowValues }
    | { kind: 'delete'; row: number }
    | { kind: 'note'; row: number; column: string };

export interface TableChanged {
    commit: string | null;
    version: string;
    /// The other tables written, where a key they name was renamed.
    others: string[];
    /// The notes made.
    notes: string[];
}

export const SEPARATOR = ';';

/// The values a `choices` cell holds.
export function choicesOf(cell: string): string[] {
    return cell === '' ? [] : cell.split(SEPARATOR);
}

export function csvPathOf(path: string): string {
    return path.replace(/\.(?:md|csv)$/, '.csv');
}

export function isTableNote(entry: { path: string; metadata?: unknown }): boolean {
    const { metadata } = entry;
    return entry.path.endsWith('.md') && typeof metadata === 'object' && metadata !== null && Object.hasOwn(metadata, 'table');
}

/// The note that declares the table whose rows the file at `path` holds, among those `entryOf` finds,
/// or `undefined` where none does. A large table goes on in `item.2.csv` after `item.csv`, unless a
/// note of that name has it for a table of its own: `Files::numbers` in `backend/src/tables.rs`.
export function declaringNoteOf<Entry extends { path: string; metadata?: unknown }>(path: string, entryOf: (path: string) => Entry | undefined): Entry | undefined {
    if (!path.endsWith('.csv')) {
        return undefined;
    }
    const stem = path.slice(0, -'.csv'.length);
    const [, first, number] = /^(.*[^/])\.([1-9]\d*)$/s.exec(stem) ?? [];
    const stems = Number(number) > 1 && Number(number) <= LAST_NUMBER ? [stem, first] : [stem];
    // Of a note whose frontmatter does not read, the listing says no more than that. Its file is then
    // none of the other table's, whose note would stand for rows it does not hold.
    const note = stems.map((one) => entryOf(`${one}.md`)).find((one) => one !== undefined && (isTableNote(one) || isUnread(one.metadata)));
    return note !== undefined && isTableNote(note) ? note : undefined;
}

// As moried lists frontmatter it could not read: why, and nothing else.
function isUnread(metadata: unknown): boolean {
    return typeof metadata === 'object' && metadata !== null && Object.keys(metadata).join() === 'error';
}

// The largest that is a table's: `LAST_NUMBER` in `backend/src/tables.rs`.
const LAST_NUMBER = 999;

export interface Ordering {
    column: number;
    descending: boolean;
}

/// The places of the rows to show: those with every word of `query` in the texts shown, in either case,
/// and in the order asked for, or without one the last first, which is what was just recorded.
export function placesOf(table: Pick<Table, 'columns' | 'rows'>, query: string, ordering: Ordering | null, among: number[] = [...table.rows.keys()]): number[] {
    const words = query.toLowerCase().split(/\s+/u).filter((word) => word !== '');
    // An image is shown, and not the path it is at.
    const read = table.columns.flatMap(({ type }, at) => (type === 'image' ? [] : [at]));
    const places = words.length === 0 ? [...among] : among.filter((place) => {
        const text = read.map((at) => table.rows[place][at]).join('\n').toLowerCase();
        return words.every((word) => text.includes(word));
    });
    if (ordering === null || table.columns[ordering.column] === undefined) {
        return places.reverse();
    }
    const { column, descending } = ordering;
    const compare = comparisonOf(table.columns[column].type);
    const direction = descending ? -1 : 1;
    // An empty cell is no least or greatest value, so it is last either way.
    return places.sort((a, b) => {
        const [one, other] = [table.rows[a][column], table.rows[b][column]];
        if (one === '' || other === '') {
            return Number(one === '') - Number(other === '') || a - b;
        }
        return direction * compare(one, other) || a - b;
    });
}

// What a view shows is worked out here for the screen and by `backend/src/tables/arrangement.rs` for
// the tools, held to each other by `fixtures/tables/views.json`.

/// The rows a view lets through, in the file's order.
export function matching(table: Pick<Table, 'columns' | 'rows'>, filters: readonly TableFilter[], today: string): number[] {
    const tests = filters.flatMap(({ column: name, any = [], last_days: days }) => {
        const at = table.columns.findIndex((column) => column.name === name);
        if (at < 0) {
            return [];
        }
        if (days !== undefined) {
            const from = daysAfter(today, 1 - days);
            return [(row: string[]) => row[at].length >= 10 && row[at].slice(0, 10) >= from && row[at].slice(0, 10) <= today];
        }
        const { type } = table.columns[at];
        return [(row: string[]) => any.includes(row[at])
            // One never ticked is as unticked as one that says so.
            || (type === 'checkbox' && row[at] === '' && any.includes('false'))
            || (type === 'choices' && choicesOf(row[at]).some((choice) => any.includes(choice)))];
    });
    return [...table.rows.keys()].filter((place) => tests.every((test) => test(table.rows[place])));
}

/// The rows at `places` added up, by the columns named in `sum`.
export function sumsOf(table: Pick<Table, 'columns' | 'rows'>, places: readonly number[], sum: readonly string[]): Record<string, string> {
    return Object.fromEntries(sum.flatMap((name) => {
        const at = table.columns.findIndex((column) => column.name === name);
        if (at < 0) {
            return [];
        }
        // A cell that holds no number is marked where it is, and adds nothing: nor does one of more digits
        // than JavaScript holds exactly, which moried marks so too.
        const isRead = (cell: string) => cell !== '' && (table.columns[at].formula !== undefined
            || (faultOf({ ...table.columns[at], type: 'number' }, cell, false) === null && cell.replace('-', '').length <= 16));
        return [[name, numberText(places.reduce((total, place) => (isRead(table.rows[place][at]) ? total + Number(table.rows[place][at]) : total), 0))]];
    }));
}

export interface TableGroup {
    value: string;
    places: number[];
}

/// The rows at `places` put together by the column `group`, in the order each group is first met. A
/// datetime is grouped by its day as it is written, which is the one it was recorded on, and a checkbox
/// never ticked with those that say they are not.
export function groupsOf(table: Pick<Table, 'columns' | 'rows'>, places: readonly number[], group: string): TableGroup[] {
    const at = table.columns.findIndex((column) => column.name === group);
    if (at < 0) {
        return [];
    }
    const { type } = table.columns[at];
    const groups = new Map<string, number[]>();
    for (const place of places) {
        const cell = table.rows[place][at];
        const value = type === 'datetime' ? cell.slice(0, 10) : type === 'checkbox' && cell === '' ? 'false' : cell;
        const held = groups.get(value);
        if (held === undefined) {
            groups.set(value, [place]);
        }
        else {
            held.push(place);
        }
    }
    return [...groups].map(([value, held]) => ({ value, places: held }));
}

// To ten digits, as `toExponential` gives it, except halfway between two: JavaScript takes the greater,
// and moried the even one.
function toTenDigits(number: number): string {
    const [, before, last, exponent] = /^(-?\d\.\d{8})(\d)50*(e.+)$/.exec(number.toExponential(30)) ?? [];
    return last !== undefined && Number(last) % 2 === 0 ? before + last + exponent : number.toExponential(9);
}

/// A number to ten digits, as moried gives one it worked out (`number_text` in
/// `backend/src/tables/formula.rs`): what is left of 0.1 + 0.2 beyond them was recorded by nobody. A
/// greater one keeps every digit before its point.
export function numberText(number: number): string {
    // Beyond 1e21 JavaScript would write an exponent.
    if (Math.abs(number) >= 1e9 && Math.abs(number) < 1e21) {
        return String(Math.sign(number) * Math.round(Math.abs(number)));
    }
    const [, sign, whole, fraction = '', exponent] = /^(-?)(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(toTenDigits(number)) ?? [];
    if (whole === undefined) {
        return String(number);
    }
    // Written out, where JavaScript would write 1e-7.
    const digits = whole + fraction;
    const point = Number(exponent) + 1;
    const [before, after] = point <= 0
        ? ['0', '0'.repeat(-point) + digits]
        : [digits.slice(0, point).padEnd(point, '0'), digits.slice(point)];
    const kept = after.replace(/0+$/, '');
    const text = kept === '' ? before : `${before}.${kept}`;
    return text === '0' ? text : sign + text;
}

/// A number as it is shown: one recorded as it was written, and one worked out with the decimals its
/// column says, or two at most, or three digits where it is less than 1.
export function shownNumber(column: TableColumn, text: string): string {
    const number = Number(text);
    if (column.formula === undefined || text === '' || Number.isNaN(number)) {
        return text;
    }
    if (column.decimals !== undefined) {
        return number.toFixed(column.decimals);
    }
    return numberText(Number(Math.abs(number) < 1 ? number.toPrecision(3) : number.toFixed(2)));
}

/// A cell as it is shown, but for what depends on the reader's clock.
export function shownText(column: TableColumn, value: string): string {
    const text = isNumeric(column) ? shownNumber(column, value) : value;
    return text !== '' && column.unit !== undefined ? `${text} ${column.unit}` : text;
}

export function isNumeric(column: TableColumn): boolean {
    return column.type === 'integer' || column.type === 'number';
}

/// What an action begins a row with. The columns that hold when it is begun are apart, for the next
/// row to have its own.
export interface BegunRow {
    title: string;
    values: RowValues;
    clock: Record<string, '=today' | '=now'>;
    edit: string[];
}

/// The row `action` begins, of the row at `row` where it is taken of one, as `act` in
/// `backend/src/tables.rs` adds it.
export function begunBy(table: Table, action: TableAction, row: number | null): BegunRow {
    return row === null
        ? begunFrom(action, null)
        : begunFrom(action, rowAt(table, row), (derived) => table.derived?.[derived]?.[row] ?? '');
}

/// The row `action` begins from what a row holds, or from none. What a formula sets is moried's to work
/// out, so `derivedAt` is asked for it: an action that `needsWrittenRow` is taken only of a row moried has.
export function begunFrom(action: TableAction, row: RowValues | null, derivedAt: (derived: number) => string = () => ''): BegunRow {
    const values: RowValues = {};
    const clock: BegunRow['clock'] = {};
    for (const { column, text = '', from, derived } of action.set) {
        if (from !== undefined) {
            values[column] = row?.[from] ?? '';
        }
        else if (derived === undefined && (text === '=today' || text === '=now')) {
            clock[column] = text;
        }
        else {
            values[column] = derived === undefined ? text : derivedAt(derived);
        }
    }
    return { title: action.name, values, clock, edit: action.edit };
}

/// Whether an action is taken only of a row moried has: one that sets what a formula comes to, or a row
/// of another table from what this one holds, which may name the row and is refused before it is there.
export function needsWrittenRow(action: TableAction): boolean {
    return action.set.some(({ derived, from }) => derived !== undefined || (from !== undefined && action.into !== undefined));
}

/// A row by its columns, those worked out included.
export function rowAt(table: Pick<Table, 'columns' | 'rows'>, row: number): RowValues {
    return Object.fromEntries(table.columns.map((column, at) => [column.name, table.rows[row]?.[at] ?? '']));
}

/// Where the row now is that was just written as `expected`, or `null` where it is not found. One added
/// is the last in the version `left` it made. One changed was at `row` in the version it was read in,
/// which a row deleted above it since has moved: of the rows that read so any will do, all alike.
export function placeOf(table: Pick<Table, 'columns' | 'rows' | 'version'>, expected: RowValues, row: number | null, left: string): number | null {
    if (row === null && table.version === left) {
        return table.rows.length - 1;
    }
    const cells = Object.entries(expected).map(([name, value]) => [table.columns.findIndex((column) => column.name === name), value] as const);
    const found = table.rows.findLastIndex((held) => cells.every(([at, value]) => held[at] === value));
    return found < 0 ? null : found;
}

const collator = new Intl.Collator(undefined, { numeric: true });

function comparisonOf(type: ColumnType): (a: string, b: string) => number {
    switch (type) {
        case 'integer':
        case 'number':
            // What does not read as a number is after every one that does.
            return (a, b) => orLast(Number(a)) - orLast(Number(b)) || collator.compare(a, b);
        case 'datetime':
            return (a, b) => orLast(Date.parse(a.replace(' ', 'T'))) - orLast(Date.parse(b.replace(' ', 'T'))) || collator.compare(a, b);
        case 'date':
        case 'checkbox':
            return (a, b) => (a < b ? -1 : a > b ? 1 : 0);
        default:
            return collator.compare;
    }
}

const orLast = (value: number): number => (Number.isNaN(value) ? Number.MAX_VALUE : value);

/// A row as a link names it (`routeForRow`): by the table's key, or by its place and what the search
/// lists it by.
export type SoughtRow = { key: string } | { row: number; name: string };

/// The name of a row as an address holds it: a cell may be longer than an address may.
export function nameInAddress(name: string): string {
    return Array.from(name.slice(0, 200)).slice(0, 100).join('');
}

/// What the search lists a row by, as `rows_of` in `backend/src/tables/searched.rs` names it.
function nameOfRow(table: Pick<Table, 'columns' | 'search'>, row: string[]): string {
    for (const name of table.search ?? []) {
        const at = table.columns.findIndex((column) => column.name === name);
        const text = at < 0 ? '' : row[at];
        if (text.trim() !== '') {
            return table.columns[at].type === 'choices' ? choicesOf(text).join(', ') : text;
        }
    }
    return '';
}

/// Where the row sought is now, or `null` where the table holds it no longer. Of several of its name, it
/// is the one nearest to where it was.
export function placeSought(table: Pick<Table, 'columns' | 'rows' | 'key' | 'search'>, sought: SoughtRow): number | null {
    if ('key' in sought) {
        const at = table.columns.findIndex((column) => column.name === table.key);
        const place = at < 0 ? -1 : table.rows.findIndex((row) => row[at] === sought.key);
        return place < 0 ? null : place;
    }
    const named = [...table.rows.keys()].filter((place) => nameInAddress(nameOfRow(table, table.rows[place])) === sought.name);
    return named.reduce<number | null>((best, place) => (best === null || Math.abs(place - sought.row) < Math.abs(best - sought.row) ? place : best), null);
}

/// Whether a file of this name is an image a column may name, as `IMAGES` in `backend/src/tables.rs` says.
export function isImageName(path: string): boolean {
    return /\.(?:png|jpe?g|gif|webp|avif|svg|bmp|ico)$/i.test(path);
}

/// Why `value` cannot be what the column holds, as far as can be told without asking moried: a row
/// named in another table, and a file, are moried's to look for.
export function faultOf(column: TableColumn, value: string, isKey: boolean): string | null {
    if (value === '') {
        return column.required || isKey ? 'Required' : null;
    }
    switch (column.type) {
        case 'integer':
            return /^-?\d{1,16}$/.test(value) ? null : 'A whole number';
        case 'number':
            return /^-?\d+(?:\.\d+)?$/.test(value) ? null : 'A number';
        case 'choices':
            return column.options === undefined && value.split(SEPARATOR).some((part) => part.trim() !== part || part === '')
                ? `Values without "${SEPARATOR}"`
                : null;
        case 'url':
            return /^https?:\/\/[^\s]+$/i.test(value) ? null : 'An http or https address';
        case 'image':
            return isImageName(value) ? null : 'The path of an image, such as a .png or a .jpg';
        default:
            return null;
    }
}

/// A datetime as it is listed. Its offset is what nearly every one has, and is said only of another;
/// the seconds where there are any. One written another way is given as it stands, since a cell may
/// hold anything and none may keep the table from being drawn.
export function datetimeText(value: string, zone: string): string {
    const [, wall, seconds = ''] = /^(\d{4}-\d\d-\d\d \d\d:\d\d)(:\d\d)?[+-]\d\d:\d\d$/.exec(value) ?? [];
    if (wall === undefined || taskInstant(value, zone) === undefined || withOffset(wall + seconds, zone) !== value) {
        return value;
    }
    return seconds === ':00' ? wall : wall + seconds;
}

/// How wide each column is drawn, in pixels: as its longest text among the first rows, within reason.
/// Worked out rather than left to the browser, which would only know the rows drawn, and so widen and
/// narrow the columns as the table is scrolled.
export function widthsOf(table: Pick<Table, 'columns' | 'rows'>, totals: Record<string, string> = {}, sample = 200): number[] {
    return table.columns.map((column, index) => {
        let longest = Math.max(textWidth(column.name) + 2, textWidth(shownText(column, totals[column.name] ?? '')) + 1);
        // An image is drawn to fit, so it asks for no more than the least a column has.
        for (const row of [...table.rows.slice(0, sample), ...table.rows.slice(-sample)]) {
            longest = Math.max(longest, column.type === 'datetime' ? 19 : column.type === 'image' ? 0 : textWidth(shownText(column, row[index].slice(0, 60))));
        }
        return Math.min(320, Math.max(64, Math.ceil(longest * 7.5) + 24));
    });
}

// In widths of a Latin letter, of which a Japanese one takes about two.
function textWidth(text: string): number {
    let width = 0;
    for (const letter of text) {
        width += (letter.codePointAt(0) ?? 0) > 0x2e7f ? 1.8 : 1;
    }
    return width;
}

/// A note declaring a table, to begin one with.
export function newTableNote(title: string): string {
    return `---
table:
    fields:
        Date: { type: date, required: true, default: =today }
        Name: text
        Amount: { type: number }
        Memo: { type: text, multiline: true }
---

# ${title}
`;
}
