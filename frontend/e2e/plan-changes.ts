import YAML from 'yaml';

// A stand-in for how moried changes the day plans (`plans::apply` in `backend/src/plans.rs`), for
// the mocked backend to answer `POST /v2/plan-changes` with. moried's own tests hold the real one;
// this follows it far enough for a test to see what a view asked for and what the day then holds.

interface Entry {
    task: string;
    result?: 'worked' | 'missed';
}
type Month = Record<string, Entry[]>;

export type Change =
    | { kind: 'plan'; date: string; task: string; result?: Entry['result']; position?: number }
    | { kind: 'record'; date: string; task: string; result?: Entry['result'] }
    | { kind: 'unplan'; date: string; task: string }
    | { kind: 'move'; from: string; to: string; task: string; position?: number }
    | { kind: 'collect'; today: string };

// Thrown for a change moried answers 409 to, with why.
export class Refused extends Error {}

const pathOf = (month: string) => `.mory/plans/${month}.yaml`;
const monthOf = (path: string) => /^\.mory\/plans\/([0-9]{4}-(?:0[1-9]|1[0-2]))\.yaml$/.exec(path)?.[1];

// As moried writes a month: days in date order, each entry's keys in one order.
function written(plan: Month): string {
    const ordered: Month = {};
    for (const date of Object.keys(plan).sort()) {
        ordered[date] = plan[date].map(({ task, result }) => ({ task, ...(result !== undefined ? { result } : {}) }));
    }
    return YAML.stringify(ordered, { indent: 4 });
}

// A month as its file reads, or why it does not: a day that is not a list is what the tests break
// one with.
function read(text: string | undefined): Month | Error {
    const value: unknown = text === undefined ? {} : YAML.parse(text) ?? {};
    if (value === null || typeof value !== 'object' || Object.values(value).some((entries) => !Array.isArray(entries))) {
        return new Error('invalid plan');
    }
    // An entry holds its task and its result alone, as `plans::Entry` takes one, so a month still
    // holding the `origin` entries once kept is refused whole: written without it, as the rest of
    // this would write it, the month would be migrated by a change moried refuses.
    for (const entry of Object.values(value).flat() as unknown[]) {
        if (entry === null || typeof entry !== 'object') {
            return new Error('invalid plan entry');
        }
        const unknown = Object.keys(entry).find((key) => key !== 'task' && key !== 'result');
        if (unknown !== undefined) {
            return new Error(`unknown field \`${unknown}\`, expected \`task\` or \`result\``);
        }
    }
    return value as Month;
}

// Makes `changes` to `files`, all of them or none, and gives the months written, each with what
// it now holds, and the months collecting left out. `statusOf` is asked only by collecting.
export function changePlans(
    files: Map<string, string>,
    changes: readonly Change[],
    statusOf: (uuid: string) => string | undefined,
): { written: { path: string; content: string }[]; leftOut: string[] } {
    const months = new Map<string, Month | Error>();
    const month = (date: string): Month => {
        const name = date.slice(0, 7);
        if (!months.has(name)) {
            months.set(name, read(files.get(pathOf(name))));
        }
        const plan = months.get(name)!;
        if (plan instanceof Error) {
            throw new Refused(`${pathOf(name)} is invalid; fix it before writing: ${plan.message}`);
        }
        return plan;
    };
    const entryOf = (date: string, task: string) => month(date)[date]?.find((entry) => entry.task === task);
    const leftOut: string[] = [];
    for (const change of changes) {
        if (change.kind === 'plan') {
            const entry = entryOf(change.date, change.task);
            if (entry !== undefined) {
                if (change.result !== undefined) {
                    entry.result = change.result;
                }
                continue;
            }
            const entries = month(change.date)[change.date] ??= [];
            entries.splice(change.position ?? entries.length, 0, {
                task: change.task,
                ...(change.result !== undefined ? { result: change.result } : {}),
            });
        }
        else if (change.kind === 'record') {
            const entry = entryOf(change.date, change.task);
            if (entry === undefined) {
                throw new Refused('This task is not planned on that date.');
            }
            if (change.result === undefined) {
                delete entry.result;
            }
            else {
                entry.result = change.result;
            }
        }
        else if (change.kind === 'unplan') {
            if (entryOf(change.date, change.task) === undefined) {
                throw new Refused('This task is not planned on that date.');
            }
            const plan = month(change.date);
            plan[change.date] = plan[change.date].filter((entry) => entry.task !== change.task);
        }
        else if (change.kind === 'move') {
            const entry = entryOf(change.from, change.task);
            if (entry === undefined) {
                throw new Refused('This task is not planned on the source day.');
            }
            if (change.from !== change.to && entryOf(change.to, change.task) !== undefined) {
                throw new Refused('This task is already planned on the destination day.');
            }
            const source = month(change.from)[change.from];
            source.splice(source.indexOf(entry), 1);
            const target = month(change.to)[change.to] ??= [];
            target.splice(change.position ?? target.length, 0, entry);
        }
        else {
            const today = month(change.today);
            for (const path of [...files.keys()].sort()) {
                const name = monthOf(path);
                if (name !== undefined && !months.has(name)) {
                    months.set(name, read(files.get(path)));
                }
            }
            const undone: string[] = [];
            for (const [name, plan] of [...months].sort(([a], [b]) => a.localeCompare(b))) {
                if (plan instanceof Error) {
                    if (name < change.today.slice(0, 7)) {
                        leftOut.push(name);
                    }
                    continue;
                }
                for (const date of Object.keys(plan).sort().filter((date) => date < change.today)) {
                    for (const entry of plan[date]) {
                        const status = statusOf(entry.task);
                        if (entry.result === undefined && status !== undefined && status !== 'done' && status !== 'canceled') {
                            entry.result = 'missed';
                            undone.push(entry.task);
                        }
                    }
                }
            }
            for (const task of undone) {
                const entries = today[change.today] ??= [];
                if (!entries.some((entry) => entry.task === task)) {
                    entries.push({ task });
                }
            }
        }
    }
    const writes: { path: string; content: string }[] = [];
    for (const [name, plan] of [...months].sort(([a], [b]) => a.localeCompare(b))) {
        if (plan instanceof Error) {
            continue;
        }
        const before = read(files.get(pathOf(name)));
        if (before instanceof Error || JSON.stringify(before) !== JSON.stringify(plan)) {
            writes.push({ path: pathOf(name), content: written(plan) });
        }
    }
    return { written: writes, leftOut };
}
