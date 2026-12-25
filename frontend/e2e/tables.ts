import YAML from 'yaml';

import type { ColumnType, Table, TableChange, TableColumn } from '../src/tables';

// A table as moried reads and changes one (`backend/src/tables.rs`), as far as the tests need: no
// cell is quoted, and no value but an empty key is found to be wrong.

type Files = Map<string, string>;

const cellsOf = (line: string) => line.split(',');

function linesOf(content: string): string[] {
    return content.split('\n').filter((line) => line !== '');
}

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
    const names = content === undefined ? Object.keys(fields) : cellsOf(header);
    const columns = names.map((name): TableColumn => {
        const field = fields[name];
        const { type = 'text', to, options, ...rest } = typeof field === 'string'
            ? { type: field }
            : Array.isArray(field) ? { type: 'choice', options: field } : Object(field);
        return {
            name,
            type: type as ColumnType,
            required: false,
            declared: name in fields,
            ...rest,
            ...(options === undefined ? {} : { options: options.map(String) }),
            ...(to === undefined ? {} : { to: `${stem.slice(0, stem.lastIndexOf('/') + 1)}${to}` }),
        };
    });
    return {
        note: declared === undefined ? null : `${stem}.md`,
        csv: `${stem}.csv`,
        title: /^# (.*)$/m.exec(text)?.[1] ?? null,
        version: content === undefined ? 'absent' : etagOf(content).replace(/"/g, ''),
        key: declared?.key ?? null,
        columns,
        rows: rows.map(cellsOf),
        problems: [],
        problem_count: 0,
    };
}

/// The CSV file `table` is after `changes`, or why it is refused.
export function changedTable(table: Table, changes: readonly TableChange[]): { content: string } | { refused: string } {
    const names = table.columns.map((column) => column.name);
    const rows: (string[] | null)[] = table.rows.map((row) => [...row]);
    for (const change of changes) {
        if (change.kind === 'delete') {
            rows[change.row] = null;
        }
        else if (change.kind === 'update') {
            rows[change.row] = names.map((name, at) => change.values[name] ?? table.rows[change.row][at]);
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
