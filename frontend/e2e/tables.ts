import YAML from 'yaml';

import type { ColumnType, Table, TableAction, TableArrangement, TableChange, TableColumn } from '../src/tables';

// A table as moried reads and changes one (`backend/src/tables.rs`), as far as the tests need: no
// cell is quoted, no value but an empty key is found to be wrong, and a formula is a name, or a name
// and another or a number with a sign between.

type Files = Map<string, string>;

const cellsOf = (line: string) => line.split(',');

function linesOf(content: string): string[] {
    return content.split('\n').filter((line) => line !== '');
}

function workedOut(formula: string, names: string[], row: string[]): string {
    const [, one, sign, other] = /^=\s*(\w+)(?:\s*([*+])\s*(\w+))?$/.exec(formula) ?? [];
    const valueOf = (text: string) => row[names.indexOf(text)] ?? text;
    if (sign === undefined) {
        return valueOf(one);
    }
    const [left, right] = [valueOf(one), valueOf(other)];
    return left === '' || right === '' ? '' : String(sign === '*' ? Number(left) * Number(right) : Number(left) + Number(right));
}

const listOf = (value: unknown): string[] => (value == null ? [] : (Array.isArray(value) ? value : [value]).map(String));

/// The table at `path`, its note or its CSV file, or `null` where there is neither.
export function tableOf(files: Files, path: string, etagOf: (content: string) => string): Table | null {
    const stem = path.replace(/\.(md|csv)$/, '');
    const text = files.get(`${stem}.md`) ?? '';
    const declared = text.startsWith('---\n') ? YAML.parse(text.split(/^---$/m)[1])?.table : undefined;
    const content = files.get(`${stem}.csv`);
    if (declared === undefined && content === undefined) {
        return null;
    }
    const fields: Record<string, unknown> = declared?.fields ?? {};
    const [header = '', ...rows] = linesOf(content ?? '');
    const recorded = content === undefined ? [] : cellsOf(header);
    const names = [...recorded, ...Object.keys(fields).filter((name) => !recorded.includes(name))];
    const beside = (link: string) => `${stem.slice(0, stem.lastIndexOf('/') + 1)}${link}`;
    const columns = names.map((name): TableColumn => {
        const field = fields[name];
        const { type = (Object(field).formula === undefined ? 'text' : 'number'), to, options, default: begun, ...rest } = typeof field === 'string'
            ? field.startsWith('=') ? { type: 'number', formula: field } : { type: field }
            : Array.isArray(field) ? { type: 'choice', options: field } : Object(field);
        return {
            name,
            type: type as ColumnType,
            required: false,
            declared: name in fields,
            ...rest,
            ...(options === undefined ? {} : { options: options.map(String) }),
            ...(begun === undefined ? {} : { default: String(begun) }),
            ...(to === undefined ? {} : { to: beside(to) }),
        };
    });
    const cells = rows.map((line) => {
        const row = cellsOf(line);
        return columns.map((column, at) => (column.formula === undefined ? row[at] ?? '' : workedOut(column.formula, recorded, row)));
    });
    const derived: string[][] = [];
    const actionsUnder = (key: string): TableAction[] => Object.entries(declared?.[key] ?? {}).map(([name, value]) => {
        const { into, set, edit } = Object(value);
        return {
            name,
            ...(into === undefined ? {} : { into: beside(into) }),
            set: Object.entries(set ?? {}).map(([column, given]) => {
                const text = given === null ? '' : String(given);
                const from = /^=\s*(\w+)$/.exec(text)?.[1];
                if (columns.some((one) => one.name === from && one.formula === undefined)) {
                    return { column, from };
                }
                return !text.startsWith('=') || text === '=today' || text === '=now'
                    ? { column, text }
                    : { column, derived: derived.push(rows.map((line) => workedOut(text, recorded, cellsOf(line)))) - 1 };
            }),
            edit: listOf(edit),
        };
    });
    return {
        note: declared === undefined ? null : `${stem}.md`,
        csv: `${stem}.csv`,
        title: /^# (.*)$/m.exec(text)?.[1] ?? null,
        version: content === undefined ? 'absent' : etagOf(content).replace(/"/g, ''),
        key: declared?.key ?? null,
        columns,
        rows: cells,
        views: Object.entries(declared?.views ?? {}).map(([name, value]): TableArrangement => {
            const { group, sum, sort, where, columns: listed } = Object(value);
            return {
                name, group, sum: listOf(sum), columns: listOf(listed),
                ...(sort == null ? {} : { sort: { descending: false, ...(typeof sort === 'object' ? sort : { by: String(sort) }) } }),
                where: Object.entries(where ?? {}).map(([column, wanted]) => {
                    const [, days] = /^last (\d+)d$/.exec(String(wanted)) ?? [];
                    return days === undefined ? { column, any: wanted === null ? [''] : listOf(wanted) } : { column, last_days: Number(days) };
                }),
            };
        }),
        actions: actionsUnder('actions'),
        row_actions: actionsUnder('row_actions'),
        derived,
        problems: [],
        problem_count: 0,
    };
}

/// The CSV file `table` is after `changes`, or why it is refused.
export function changedTable(table: Table, changes: readonly TableChange[]): { content: string } | { refused: string } {
    const recorded = table.columns.flatMap((column, at) => (column.formula === undefined ? [at] : []));
    const names = recorded.map((at) => table.columns[at].name);
    const before = table.rows.map((row) => recorded.map((at) => row[at]));
    const rows: (string[] | null)[] = before.map((row) => [...row]);
    for (const change of changes) {
        if (change.kind === 'delete') {
            rows[change.row] = null;
        }
        else if (change.kind === 'update') {
            rows[change.row] = names.map((name, at) => change.values[name] ?? before[change.row][at]);
        }
        else if (change.kind === 'add') {
            if (table.key !== null && (change.values[table.key] ?? '') === '') {
                return { refused: `A row needs a ${table.key}.` };
            }
            rows.push(names.map((name) => change.values[name] ?? ''));
        }
    }
    return { content: `${[names, ...rows.filter((row) => row !== null)].map((row) => row.join(',')).join('\n')}\n` };
}
