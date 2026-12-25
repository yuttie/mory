import { defineStore } from 'pinia';
import { shallowReactive, watch } from 'vue';

import * as api from '@/api';
import { readRecord, TABLE_KEY_PREFIX, writeRecord } from '@/idb';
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
    /// The rows added that moried has not written yet, the oldest first. They are shown at once, so
    /// that recording several never waits for the network.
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

    async function read(csv: string): Promise<void> {
        const began = session;
        if (of(csv).table === null) {
            const kept = await readRecord<Kept>(TABLE_KEY_PREFIX + csv);
            if (kept && began === session && of(csv).table === null) {
                etags.set(csv, kept.etag);
                put(csv, { table: kept.table });
            }
        }
        try {
            const answer = await whileSignedIn(() => api.getTable(csv, etags.get(csv)));
            if (began !== session) {
                return;
            }
            if (answer.table === null) {
                put(csv, { error: null, missing: false });
                return;
            }
            put(csv, { table: answer.table, error: null, missing: false });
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
            }
            put(csv, {
                ...(gone ? { table: null } : {}),
                missing: status === 404,
                error: status === 404 ? null : api.refusalOf(error) ?? String(error),
            });
        }
    }

    // One change of a table after another, since each is made of the rows as the one before left them.
    function inTurn<T>(csv: string, make: () => Promise<T>): Promise<T> {
        const made = (queues.get(csv) ?? Promise.resolve()).then(make);
        queues.set(csv, made.catch(() => undefined));
        return made;
    }

    async function send(csv: string, version: string, changes: readonly TableChange[]): Promise<TableChanged> {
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
        await Promise.all([csv, ...changed.others.filter((other) => held.has(other))].map(load));
        return changed;
    }

    /// Changes rows of the table `made` was read as, whose places the changes name, and resolves once
    /// the table shown holds them.
    function change(made: Table, changes: readonly TableChange[]): Promise<TableChanged> {
        return inTurn(made.csv, () => send(made.csv, made.version, changes));
    }

    /// Adds a row, which is shown before moried has written it. Rejects where it was not added, and
    /// the row is then shown no longer.
    function add(csv: string, values: RowValues): Promise<TableChanged> {
        put(csv, { adding: [...of(csv).adding, values] });
        return inTurn(csv, async () => {
            try {
                return await send(csv, of(csv).table?.version ?? 'absent', [{ kind: 'add', values }]);
            }
            finally {
                put(csv, { adding: of(csv).adding.filter((adding) => adding !== values) });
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
        }
    }, { flush: 'sync' });

    return { of, load, change, add };
});
