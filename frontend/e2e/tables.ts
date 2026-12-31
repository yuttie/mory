import YAML from 'yaml';

import type { ColumnType, Table, TableAction, TableAnswer, TableArrangement, TableChange, TableColumn } from '../src/tables';

// A table as moried reads and changes one (`backend/src/tables.rs`), as far as the tests need: no
// cell is quoted, no value but an empty key is found to be wrong, and a formula is a name, or a name
// and another or a number with a sign between. The files of a table have the same columns, and none
// is ever full.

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

/// The table at `path`, its note or one of its CSV files, or `null` where there is neither.
export function tableOf(files: Files, path: string, etagOf: (content: string) => string): Required<Pick<Table, 'files' | 'derived'>> & Table | null {
    const declaredAt = (note: string) => {
        const text = files.get(note) ?? '';
        return text.startsWith('---\n') ? YAML.parse(text.split(/^---$/m)[1])?.table : undefined;
    };
    const own = path.replace(/\.(md|csv)$/, '');
    const first = own.replace(/\.\d+$/, '');
    const stem = path.endsWith('.csv') && declaredAt(`${own}.md`) === undefined && declaredAt(`${first}.md`) !== undefined ? first : own;
    const text = files.get(`${stem}.md`) ?? '';
    const declared = declaredAt(`${stem}.md`);
    const parts = [`${stem}.csv`, ...declared === undefined ? [] : Array.from({ length: 8 }, (_, at) => `${stem}.${at + 2}.csv`)]
        .filter((csv) => files.has(csv))
        .map((csv) => ({ csv, content: files.get(csv)!, count: linesOf(files.get(csv)!).length - 1 }));
    if (declared === undefined && parts.length === 0) {
        return null;
    }
    const fields: Record<string, unknown> = declared?.fields ?? {};
    const rows = parts.flatMap(({ content }) => linesOf(content).slice(1));
    const recorded = parts.length === 0 ? [] : cellsOf(linesOf(parts[0].content)[0]);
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
            ...(begun == null ? {} : { default: String(begun) }),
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
    const actions = { actions: actionsUnder('actions'), row_actions: actionsUnder('row_actions') };
    let from = 0;
    return {
        note: declared === undefined ? null : `${stem}.md`,
        csv: `${stem}.csv`,
        title: /^# (.*)$/m.exec(text)?.[1] ?? null,
        version: parts.length === 0 ? 'absent' : etagOf(parts.map(({ content }) => content).join('')).replace(/"/g, ''),
        key: declared?.key ?? null,
        search: listOf(declared?.search),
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
        ...actions,
        derived,
        files: parts.map(({ csv, count }) => {
            const [start, end] = [from, from += count];
            return { csv, count, tag: etagOf(JSON.stringify([cells, ...derived].map((all) => all.slice(start, end)))).replace(/"/g, '') };
        }),
        problems: [],
        problem_count: 0,
    };
}

/// `table` as it is given to a reader who holds the rows `holds` names.
export function givenTo(table: NonNullable<ReturnType<typeof tableOf>>, holds: readonly string[]): TableAnswer {
    const { rows, derived, files, ...head } = table;
    let from = 0;
    return {
        ...head,
        files: files.map((file) => {
            const [start, end] = [from, from += file.count];
            return holds.includes(file.tag) ? file : { ...file, rows: rows.slice(start, end), derived: derived.map((cells) => cells.slice(start, end)) };
        }),
    };
}

/// The CSV files `changes` write of `table`, each with its content, or why they are refused.
export function changedTable(table: NonNullable<ReturnType<typeof tableOf>>, changes: readonly TableChange[]): { written: Map<string, string> } | { refused: string } {
    const recorded = table.columns.flatMap((column, at) => (column.formula === undefined ? [at] : []));
    const names = recorded.map((at) => table.columns[at].name);
    const before = table.rows.map((row) => recorded.map((at) => row[at]));
    const rows: (string[] | null)[] = before.map((row) => [...row]);
    const holders = table.files.length === 0 ? [table.csv] : table.files.map(({ csv }) => csv);
    const heldBy = table.files.flatMap(({ csv, count }) => Array<string>(count).fill(csv));
    const changed = new Set<string>();
    for (const change of changes) {
        if (change.kind === 'add') {
            heldBy.push(holders.at(-1)!);
        }
        changed.add(change.kind === 'add' ? holders.at(-1)! : heldBy[change.row]);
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
    const contentOf = (csv: string) => `${[names, ...rows.filter((row, at) => row !== null && heldBy[at] === csv)].map((row) => row!.join(',')).join('\n')}\n`;
    return { written: new Map([...changed].map((csv) => [csv, contentOf(csv)])) };
}
