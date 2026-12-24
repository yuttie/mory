import { computed, ref, watch } from 'vue';
import { defineStore } from 'pinia';
import axios from 'axios';
import { refusalOf } from '@/api';
import { whileSignedIn } from '@/signed-in';
import { useFilesStore } from '@/stores/files';
import { SavedUnlisted } from '@/stores/tasks';
import { planMonthOf, readPlan, type MonthPlan, type PlanChange, type PlanResult, type PlansChanged } from '@/plans';

const planPath = (month: string) => `.mory/plans/${month}.yaml`;
// Only a file named for a month holds a plan. One named otherwise, such as `2026-13.yaml`, is never
// read as one, and the health check reports it.
function listedMonths(entries: readonly { path: string }[]): string[] {
    return entries.map((entry) => planMonthOf(entry.path)).filter((month): month is string => month !== null);
}
export const usePlansStore = defineStore('plans', () => {
    const files = useFilesStore();
    const months = ref<Record<string, MonthPlan>>({});
    const errors = ref<Record<string, string>>({});
    const etags = new Map<string, string>();
    // The commit each month's last read began at, or `null` where it reached no file to read,
    // failing for moried or the network rather than for what the file holds: what needs the plans
    // as of a commit, as the health checks do, tells by it whether a month's error is its file's.
    const readCommits = new Map<string, string | null>();
    let queue: Promise<unknown> = Promise.resolve();
    let historyRequested = false;
    function serialize<T>(operation: () => Promise<T>): Promise<T> {
        const result = queue.then(operation);
        queue = result.catch(() => undefined);
        return result;
    }
    async function readMonth(month: string): Promise<void> {
        if (!/^[0-9]{4}-(0[1-9]|1[0-2])$/.test(month)) {
            throw new Error('Use a month in YYYY-MM format.');
        }
        const commit = files.commitId;
        try {
            const version = await files.readVersion(planPath(month), etags.get(month));
            if (version.content !== null) {
                try {
                    months.value[month] = readPlan(version.content, month);
                }
                catch (error) {
                    // What an earlier read held of the month is not what its file says now, so
                    // none of it is shown or collected. A month that only failed to be fetched,
                    // as while moried restarts, keeps it: its file may well be unchanged.
                    delete months.value[month];
                    etags.delete(month);
                    throw error;
                }
                // Only named to moried for it to say the month is unchanged: the plans are
                // changed by asking moried, never written over a month read here.
                if (version.etag === undefined) {
                    etags.delete(month);
                }
                else {
                    etags.set(month, version.etag);
                }
            }
            delete errors.value[month];
            readCommits.set(month, commit);
        }
        catch (error) {
            if (axios.isAxiosError(error) && error.response?.status === 404) {
                // A month with no file is read again at each commit and nearly always still has
                // none. The empty plan held for it is kept then, as a month whose file is unchanged
                // keeps its plan, or `days` and all drawn from it would be worked out anew.
                if (etags.get(month) !== 'absent' || !(month in months.value)) {
                    months.value[month] = {};
                }
                etags.set(month, 'absent');
                delete errors.value[month];
                readCommits.set(month, commit);
            }
            else {
                errors.value[month] = String(error);
                readCommits.set(month, axios.isAxiosError(error) ? null : commit);
                throw error;
            }
        }
    }
    // Every month, each on its own: a month that does not read is refused whole, but it must not
    // keep the months after it from being read, or the planned days they hold would go unseen.
    // What failed is named once all are read, and kept in `errors` for the views that show it.
    async function readMonths(wanted: Iterable<string>): Promise<void> {
        const failures = await failuresOf(wanted);
        if (failures.length > 0) {
            throw new Error(`These day plans could not be read: ${failures.join('; ')}`);
        }
    }
    async function failuresOf(wanted: Iterable<string>): Promise<string[]> {
        const failures: string[] = [];
        for (const month of [...new Set(wanted)].sort()) {
            try {
                await readMonth(month);
            }
            catch (error) {
                failures.push(`${month}: ${error instanceof Error ? error.message : String(error)}`);
            }
        }
        return failures;
    }
    function loadMonths(visible: readonly string[]): Promise<void> {
        return serialize(() => readMonths(visible));
    }
    /// Reads each of `wanted` unless its last read began at `commit` and reached its file, after
    /// the reads queued before: what needs the plans as of a commit, as the health checks do,
    /// nearly always finds them read by the reload at each commit below.
    function loadMonthsAt(commit: string, wanted: readonly string[]): Promise<void> {
        return serialize(() => readMonths(wanted.filter((month) => readCommits.get(month) !== commit)));
    }
    // The months held and listed, and those known only by their error: a refused month is not
    // held, and must still be read again, so that it stops failing once its file is fixed or gone.
    function knownMonths(): string[] {
        return [...Object.keys(months.value), ...Object.keys(errors.value), ...listedMonths(files.entries)];
    }
    async function loadAll(): Promise<void> {
        historyRequested = true;
        await whileSignedIn(() => files.refresh());
        await readMonths(knownMonths());
    }
    // Asks moried for `changes`, which makes them in one commit or refuses them all, as it does
    // for the plan tools: what a change comes to is not worked out here. The months it wrote are
    // read again before this resolves, so the views draw the plan as it now stands. Rejects with
    // `SavedUnlisted` where it made them and a month could not be read again: they are not to be asked
    // for a second time.
    //
    // A refusal mostly means the view asked about a plan it no longer shows as it is -- a task
    // taken off the day on another device, say -- so the months named are read again then too.
    function change(changes: readonly PlanChange[]): Promise<PlansChanged> {
        return serialize(async () => {
            let changed: PlansChanged;
            try {
                changed = await files.changePlans(changes);
            }
            catch (error) {
                const why = refusalOf(error);
                if (why !== undefined) {
                    const named = changes.flatMap((change) => change.kind === 'move' ? [change.from, change.to] : change.kind === 'collect' ? [change.today] : [change.date]);
                    await readMonths(named.map((date) => date.slice(0, 7)).filter((month) => /^[0-9]{4}-(0[1-9]|1[0-2])$/.test(month))).catch(() => undefined);
                    throw new Error(why, { cause: error });
                }
                throw error;
            }
            const unread = await failuresOf(changed.months);
            if (unread.length > 0) {
                throw new SavedUnlisted(undefined, unread.join('; '), 'the day plans');
            }
            return changed;
        });
    }
    async function planTask(date: string, uuid: string, position?: number): Promise<void> {
        await change([{ kind: 'plan', date, task: uuid, ...(position === undefined ? {} : { position }) }]);
    }
    // Work done on a day, planned there or not: one change, so one commit puts the task on the
    // day and records it worked, or records it on the entry already there, which keeps its place.
    async function logWork(date: string, uuid: string): Promise<void> {
        await change([{ kind: 'plan', date, task: uuid, result: 'worked' }]);
    }
    async function recordResult(date: string, uuid: string, result?: PlanResult): Promise<void> {
        await change([{ kind: 'record', date, task: uuid, ...(result === undefined ? {} : { result }) }]);
    }
    // To `position` among the entries of `to` other than the one moved, which is how a day is
    // reordered too: `from` and `to` are then the same day.
    async function moveTask(from: string, to: string, uuid: string, position: number): Promise<void> {
        await change([{ kind: 'move', from, to, task: uuid, position }]);
    }
    async function unplanTask(date: string, uuid: string): Promise<void> {
        await change([{ kind: 'unplan', date, task: uuid }]);
    }
    async function collect(today: string): Promise<void> {
        const { left_out: leftOut } = await change([{ kind: 'collect', today }]);
        // Thrown once the rest is collected, so the error alert says what was not.
        if (leftOut.length > 0) {
            throw new Error(`Left out ${leftOut.join(', ')}, which could not be read, and collected undone tasks from the other months. Collect again once ${leftOut.length === 1 ? 'it reads' : 'they read'}.`);
        }
    }
    /// The commit the last read of `month` began at, or `null` if it reached no file or none has
    /// been made.
    function readAt(month: string): string | null {
        return readCommits.get(month) ?? null;
    }
    const days = computed(() => Object.assign({}, ...Object.values(months.value)) as MonthPlan);
    function plannedDays(uuid: string): string[] {
        return Object.entries(days.value).filter(([, entries]) => entries.some((entry) => entry.task === uuid.toLowerCase())).map(([date]) => date).sort();
    }
    function missedCount(uuid: string): number {
        return Object.values(days.value).flat().filter((entry) => entry.task === uuid.toLowerCase() && entry.result === 'missed').length;
    }
    // Repository commits include external MCP edits and deleted plan files.
    watch(() => files.commitId, (commit) => {
        if (commit && (historyRequested || Object.keys(months.value).length > 0 || Object.keys(errors.value).length > 0)) {
            void loadMonths(knownMonths()).catch(() => undefined);
        }
    });
    return { months, days, errors, readAt, loadMonths, loadMonthsAt, loadAll: () => serialize(loadAll), change, planTask, logWork, moveTask, recordResult, unplanTask, collect, plannedDays, missedCount };
});
