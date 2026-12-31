import { defineStore } from 'pinia';
import { shallowReactive, watch } from 'vue';

import * as api from '@/api';
import { deleteRecord, readRecord, TABLE_KEY_PREFIX, writeRecord } from '@/idb';
import { whileSignedIn } from '@/signed-in';
import { useAppStore } from '@/stores/app';
import { useFilesStore } from '@/stores/files';
import { type RowValues, type Table, type TableChange, type TableChanged, csvPathOf } from '@/tables';

// A table as it was last read, with what is on its way into it.
export interface HeldTable {
    /// `null` until it has been read, and where there is none.
    table: Table | null;
    /// Why it could not be read, or `null`.
    error: string | null;
    missing: boolean;
    /// The rows added that `table` was read without, the oldest first: on their way, or written with the
    /// read after it failed. They are shown at once, so that recording several never waits for the
    /// network.
    adding: RowValues[];
}

interface Kept {
    table: Table;
    etag: string;
}

// The tables: read from moried, kept in the browser so that one opened again is there at once, and
// changed by asking moried. What is kept is only what was last read, shown until moried says whether
// it still holds, and it goes with the listing when the session ends.
export const useTablesStore = defineStore('tables', () => {
    const files = useFilesStore();

    // Each by its CSV file, which its note's path names as well.
    const held = shallowReactive(new Map<string, HeldTable>());
    const etags = new Map<string, string>();
    // One read of each at a time, and one asked for meanwhile after it: the one under way may have
    // been answered before the change that asked.
    const reading = new Map<string, { promise: Promise<void>; again: boolean }>();
    const queues = new Map<string, Promise<unknown>>();
    // How the last change left each table, until a read begun after it is answered: its version, and
    // the rows added by then.
    const left = new Map<string, { version: string; rows: readonly RowValues[] }>();
    // Raised as the session ends, for a read begun in it to leave nothing behind.
    let session = 0;

    function of(path: string): HeldTable {
        return held.get(csvPathOf(path)) ?? { table: null, error: null, missing: false, adding: [] };
    }

    function put(csv: string, change: Partial<HeldTable>): void {
        held.set(csv, { ...of(csv), ...change });
    }

    /// Reads a table, showing first what the browser kept of it. Never rejects: what fails is said
    /// by `error`.
    function load(path: string): Promise<void> {
        const csv = csvPathOf(path);
        const under = reading.get(csv);
        if (under !== undefined) {
            under.again = true;
            return under.promise;
        }
        const state = { again: false, promise: Promise.resolve() };
        state.promise = (async () => {
            try {
                do {
                    state.again = false;
                    await read(csv);
                } while (state.again);
            }
            finally {
                reading.delete(csv);
            }
        })();
        reading.set(csv, state);
        return state.promise;
    }

    /// The table at `path`, read first where it has not been, or `null` where it cannot be.
    async function ready(path: string): Promise<Table | null> {
        if (of(path).table === null) {
            await load(path);
        }
        return of(path).table;
    }

    async function read(csv: string): Promise<void> {
        const began = session;
        const before = left.get(csv);
        if (of(csv).table === null) {
            const kept = await readRecord<Kept>(TABLE_KEY_PREFIX + csv);
            if (kept && began === session && of(csv).table === null) {
                etags.set(csv, kept.etag);
                // One kept by a mory that knew no views holds none.
                put(csv, { table: { ...kept.table, views: kept.table.views ?? [], actions: kept.table.actions ?? [], row_actions: kept.table.row_actions ?? [] } });
            }
        }
        try {
            const shown = of(csv).table;
            const answer = await whileSignedIn(() => api.getTable(csv, etags.get(csv), shown));
            if (began !== session) {
                return;
            }
            const adding = caughtUp(csv, before);
            if (answer.table === null) {
                put(csv, { error: null, missing: false, adding });
                return;
            }
            put(csv, { table: answer.table, error: null, missing: false, adding });
            if (answer.etag === undefined) {
                etags.delete(csv);
            }
            else {
                etags.set(csv, answer.etag);
                void writeRecord(TABLE_KEY_PREFIX + csv, { table: answer.table, etag: answer.etag } satisfies Kept);
            }
        }
        catch (error) {
            if (began !== session) {
                return;
            }
            const status = api.statusOf(error);
            // Answered so, what was read before is not what is there now. Unanswered, as offline, it
            // may well be, and stays to be looked at.
            const gone = status === 404 || status === 409;
            if (gone) {
                etags.delete(csv);
                void deleteRecord(TABLE_KEY_PREFIX + csv);
            }
            put(csv, {
                ...(gone ? { table: null, adding: caughtUp(csv, before) } : {}),
                missing: status === 404,
                error: status === 404 ? null : api.refusalOf(error) ?? String(error),
            });
        }
    }

    /// Forgets how the last change left a table, now that a read begun after it is answered, and returns
    /// the rows still to be shown beside what was read.
    function caughtUp(csv: string, before: { rows: readonly RowValues[] } | undefined): RowValues[] {
        if (before !== undefined && left.get(csv) === before) {
            left.delete(csv);
        }
        return of(csv).adding.filter((row) => before?.rows.includes(row) !== true);
    }

    // A row is shown as soon as it is added, and the dialog that held it is closed or holds the next: the
    // page is all there is of it until moried has it.
    let underWay = 0;
    function askToStay(event: BeforeUnloadEvent): void {
        event.preventDefault();
        event.returnValue = '';
    }

    // One change of a table after another, since each is made of the rows as the one before left them.
    function inTurn<T>(csv: string, make: () => Promise<T>): Promise<T> {
        if (underWay === 0) {
            window.addEventListener('beforeunload', askToStay);
        }
        underWay += 1;
        const made = (queues.get(csv) ?? Promise.resolve()).then(make).finally(() => {
            underWay -= 1;
            if (underWay === 0) {
                window.removeEventListener('beforeunload', askToStay);
            }
        });
        queues.set(csv, made.catch(() => undefined));
        return made;
    }

    async function send(csv: string, version: string, changes: readonly TableChange[], added: readonly RowValues[] = []): Promise<TableChanged> {
        const began = session;
        let changed: TableChanged;
        try {
            changed = await files.changeTable(csv, version, changes);
        }
        catch (error) {
            // Refused, the table may be another than the one shown.
            const why = api.refusalOf(error);
            void load(csv);
            throw why === undefined ? error : new Error(why, { cause: error });
        }
        if (began === session) {
            left.set(csv, { version: changed.version, rows: [...left.get(csv)?.rows ?? [], ...added] });
        }
        await Promise.all([csv, ...changed.others.filter((other) => held.has(other))].map(load));
        return changed;
    }

    /// Changes rows of the table `made` was read as, whose places the changes name, and resolves once
    /// the table shown holds them. The places are those of that version, whatever was changed since.
    function change(made: Table, changes: readonly TableChange[]): Promise<TableChanged> {
        return inTurn(made.csv, () => send(made.csv, made.version, changes));
    }

    /// Adds a row, which is shown before moried has written it. Rejects where it was not added, and
    /// the row is then shown no longer.
    ///
    /// It names the version the change before it left, though the read after that failed: moried takes
    /// a row that reads as one made since the version named for the same one, sent again after its
    /// answer was lost, and would write only the first of two rows alike.
    function add(csv: string, values: RowValues): Promise<TableChanged> {
        put(csv, { adding: [...of(csv).adding, values] });
        return inTurn(csv, async () => {
            try {
                return await send(csv, left.get(csv)?.version ?? of(csv).table?.version ?? 'absent', [{ kind: 'add', values }], [values]);
            }
            finally {
                if (left.get(csv)?.rows.includes(values) !== true) {
                    put(csv, { adding: of(csv).adding.filter((adding) => adding !== values) });
                }
            }
        });
    }

    // Signed out, nothing of a table is kept in memory. As a session expires, what is open stays under
    // the login, as the listing does. What is on disk goes with the listing's rows either way.
    const app = useAppStore();
    watch(() => app.hasBegun, (hasBegun) => {
        if (!hasBegun) {
            session += 1;
            held.clear();
            etags.clear();
            left.clear();
        }
    }, { flush: 'sync' });

    return { of, load, ready, change, add };
});
