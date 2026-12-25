// A table as moried gives it, and how the web app lists it. What a cell may hold and what a change
// does are moried's to say (`backend/src/tables.rs`); here a table is only put in order, narrowed and
// drawn, and a row checked for what would certainly be refused before it is sent.

import { taskInstant, withOffset } from '@/urgency';

export type ColumnType = 'text' | 'integer' | 'number' | 'date' | 'datetime' | 'checkbox' | 'choice' | 'choices' | 'relation' | 'url' | 'note';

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
    /// Whether the schema has the column; one only the file has is text.
    declared: boolean;
    /// Whether what the schema says of it does not read, so that nothing is written to it.
    unread?: boolean;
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
    columns: TableColumn[];
    /// Each row as its cells, in the order of `columns`.
    rows: string[][];
    problems: TableProblem[];
    problem_count: number;
    suggestion?: string;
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

export interface Ordering {
    column: number;
    descending: boolean;
}

/// The places of the rows to show: those with every word of `query` in some cell, in either case,
/// and in the order asked for, or without one the last first, which is what was just recorded.
export function placesOf(table: Pick<Table, 'columns' | 'rows'>, query: string, ordering: Ordering | null): number[] {
    const words = query.toLowerCase().split(/\s+/u).filter((word) => word !== '');
    const places: number[] = [];
    table.rows.forEach((row, place) => {
        if (words.length > 0) {
            const text = row.join('\n').toLowerCase();
            if (!words.every((word) => text.includes(word))) {
                return;
            }
        }
        places.push(place);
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

/// Why `value` cannot be what the column holds, as far as can be told without asking moried: a row
/// named in another table, and a note, are moried's to look for.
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
export function widthsOf(table: Pick<Table, 'columns' | 'rows'>, sample = 200): number[] {
    return table.columns.map((column, index) => {
        const unit = column.unit === undefined ? 0 : textWidth(column.unit) + 1;
        let longest = textWidth(column.name) + 2;
        for (const row of [...table.rows.slice(0, sample), ...table.rows.slice(-sample)]) {
            longest = Math.max(longest, column.type === 'datetime' ? 19 : textWidth(row[index].slice(0, 60)) + unit);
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
