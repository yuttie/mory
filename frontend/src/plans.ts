import YAML from 'yaml';

export type PlanResult = 'worked' | 'missed';
export interface PlanEntry {
    task: string;
    result?: PlanResult;
}
export type MonthPlan = Record<string, PlanEntry[]>;

/// One change to the day plans, as moried takes it at `POST /v2/plan-changes` and makes it
/// (`plans::Change` in `backend/src/plans.rs`). The web app only reads a plan: what a change comes
/// to, and what is refused, is moried's to say, as it is for the plan tools.
export type PlanChange =
    // Put a task on a day, at `position` among its entries or after them all, with `result`
    // recorded on it, on one already there too: `worked` logs work on a day in one change.
    | { kind: 'plan'; date: string; task: string; result?: PlanResult; position?: number }
    // Record how an entry went, or with no result, that nothing is recorded yet.
    | { kind: 'record'; date: string; task: string; result?: PlanResult }
    | { kind: 'unplan'; date: string; task: string }
    // Move an entry, as it is, within its day or to another.
    | { kind: 'move'; from: string; to: string; task: string; position?: number }
    // Mark what was planned before `today` and left undone as missed, and plan it on `today`.
    | { kind: 'collect'; today: string };

export interface PlansChanged {
    /// The commit made, or `null` when the plans already said all of it.
    commit: string | null;
    /// The months written, as `YYYY-MM`.
    months: string[];
    /// The months before today's that collecting passed over, since they do not read.
    left_out: string[];
}
export const PLAN_UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

/// The month a file under `.mory/plans/` holds the plan of, or `null` for one no plan is read from.
/// The store reads only these, and the health check reports any other file there, so both ask here.
export function planMonthOf(path: string): string | null {
    return /^\.mory\/plans\/([0-9]{4}-(?:0[1-9]|1[0-2]))\.yaml$/.exec(path)?.[1] ?? null;
}

export function isPlanDate(value: string): boolean {
    if (!/^[0-9]{4}-[0-9]{2}-[0-9]{2}$/.test(value)) {
        return false;
    }
    const date = new Date(`${value}T00:00:00Z`);
    return Number.isFinite(date.valueOf()) && date.toISOString().slice(0, 10) === value;
}

export function readPlan(text: string, month: string): MonthPlan {
    const value: unknown = YAML.parse(text) ?? {};
    // A tagged mapping such as `!!omap` parses to a `Map`, whose days `Object.entries` cannot see:
    // read as empty, the month would be saved back without them.
    if (value === null || typeof value !== 'object' || Object.getPrototypeOf(value) !== Object.prototype) {
        throw new Error('A plan file must map dates to ordered entries.');
    }
    const result: MonthPlan = {};
    for (const [date, entries] of Object.entries(value)) {
        if (!isPlanDate(date) || !date.startsWith(`${month}-`) || !Array.isArray(entries)) {
            throw new Error(`Invalid plan day ${date} in ${month}.`);
        }
        const seen = new Set<string>();
        result[date] = entries.map((entry: unknown) => {
            if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
                throw new Error(`Invalid plan entry on ${date}.`);
            }
            const item = entry as Record<string, unknown>;
            // Named, since a key a plan once kept, such as `origin`, is otherwise hard to tell
            // from a typo.
            const unknown = Object.keys(item).filter((key) => !['task', 'result'].includes(key));
            if (unknown.length > 0) {
                throw new Error(`Invalid plan entry on ${date}: an entry holds a task UUID and an optional result, worked or missed, and no ${unknown.join(' or ')}.`);
            }
            if (typeof item.task !== 'string' || !PLAN_UUID.test(item.task) || (item.result !== undefined && (typeof item.result !== 'string' || !['worked', 'missed'].includes(item.result)))) {
                throw new Error(`Invalid plan entry on ${date}. Use task UUID and optional result worked/missed.`);
            }
            const task = item.task.toLowerCase();
            if (seen.has(task)) {
                throw new Error(`Duplicate task ${task} on ${date}.`);
            }
            seen.add(task);
            return { task, ...(item.result !== undefined ? { result: item.result as PlanResult } : {}) };
        });
    }
    return result;
}
