import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import YAML from 'yaml';
import { reactive } from 'vue';

const files = vi.hoisted(() => ({ readVersion: vi.fn(), changePlans: vi.fn(), refresh: vi.fn(), entries: [] as { path: string }[], commitId: null as string | null }));
vi.mock('@/stores/files', async () => {
    const { reactive } = await import('vue');
    return { useFilesStore: () => reactive(files) };
});
import { usePlansStore } from '@/stores/plans';
import type { MonthPlan } from '@/plans';
const A = '4955857d-3267-4b94-83f2-538a428970d7';
const B = '2a997a71-0d2b-4938-b8ff-5178c28a5ad9';
let repository: Map<string, { content: string; etag: string }>;
let version: number;
beforeEach(() => {
    setActivePinia(createPinia());
    vi.resetAllMocks();
    repository = new Map();
    version = 0;
    files.entries = [];
    files.commitId = null;
    files.refresh.mockResolvedValue([]);
    files.readVersion.mockImplementation(async (path: string, etag?: string) => {
        const file = repository.get(path);
        if (!file) {
            throw { isAxiosError: true, response: { status: 404 } };
        }
        return { content: etag === file.etag ? null : file.content, etag: file.etag };
    });
});

// moried making the next change asked for: it leaves each month of `written` as given, and says
// which it wrote and which it left out.
function answered(written: Record<string, MonthPlan>, leftOut: string[] = []): void {
    files.changePlans.mockImplementationOnce(async () => {
        for (const [month, plan] of Object.entries(written)) {
            repository.set(`.mory/plans/${month}.yaml`, { content: YAML.stringify(plan), etag: `v${++version}` });
        }
        const months = Object.keys(written);
        return { commit: months.length > 0 ? `c${version}` : null, months, left_out: leftOut };
    });
}

// moried refusing the next change asked for, the repository being as `found` leaves it.
function refused(why: string, found: () => void = () => undefined): void {
    files.changePlans.mockImplementationOnce(async () => {
        found();
        throw { isAxiosError: true, response: { status: 409, data: why } };
    });
}

describe('monthly plan store', () => {
    it('discovers the first external plan after an empty history load', async () => {
        const store = usePlansStore();
        await store.loadAll();
        repository.set('.mory/plans/2026-11.yaml', { content: YAML.stringify({ '2026-11-05': [{ task: A, origin: 'planned' }] }), etag: 'external' });
        const shared = reactive(files);
        shared.entries = [{ path: '.mory/plans/2026-11.yaml' }];
        shared.commitId = 'first-plan';
        await vi.waitFor(() => expect(store.plannedDays(A)).toEqual(['2026-11-05']));
    });
    it('discovers months added externally after history was first loaded', async () => {
        const store = usePlansStore();
        await store.loadMonths(['2026-10']);
        repository.set('.mory/plans/2026-11.yaml', { content: YAML.stringify({ '2026-11-05': [{ task: A, origin: 'planned' }] }), etag: 'external' });
        const shared = reactive(files);
        shared.entries = [{ path: '.mory/plans/2026-11.yaml' }];
        shared.commitId = 'external';
        await vi.waitFor(() => expect(store.plannedDays(A)).toEqual(['2026-11-05']));
    });
    it('reads again at each commit a month it knows only by its error', async () => {
        repository.set('.mory/plans/2026-07.yaml', { content: '2026-07-05: invalid', etag: 'bad' });
        repository.set('.mory/plans/2026-08.yaml', { content: '2026-08-05: invalid', etag: 'bad' });
        files.entries = [{ path: '.mory/plans/2026-07.yaml' }, { path: '.mory/plans/2026-08.yaml' }];
        const store = usePlansStore();
        // As the home page asks for today's month alone, holding no month that read.
        await expect(store.loadMonths(['2026-07', '2026-08'])).rejects.toThrow('2026-08');
        expect(Object.keys(store.errors)).toEqual(['2026-07', '2026-08']);
        repository.set('.mory/plans/2026-07.yaml', { content: YAML.stringify({ '2026-07-05': [{ task: A, origin: 'planned' }] }), etag: 'fixed' });
        repository.delete('.mory/plans/2026-08.yaml');
        const shared = reactive(files);
        shared.entries = [{ path: '.mory/plans/2026-07.yaml' }];
        shared.commitId = 'fixed';
        await vi.waitFor(() => expect(store.errors).toEqual({}));
        expect(store.plannedDays(A)).toEqual(['2026-07-05']);
    });
    it('says which commit each month was last read at, and none for a read that reached no file', async () => {
        repository.set('.mory/plans/2026-07.yaml', { content: YAML.stringify({ '2026-07-05': [{ task: A, origin: 'planned' }] }), etag: 'good' });
        repository.set('.mory/plans/2026-08.yaml', { content: '2026-08-05: invalid', etag: 'bad' });
        reactive(files).commitId = 'c1';
        const store = usePlansStore();
        await expect(store.loadMonths(['2026-07', '2026-08', '2026-09'])).rejects.toThrow('2026-08');
        expect(['2026-07', '2026-08', '2026-09'].map(store.readAt)).toEqual(['c1', 'c1', 'c1']);
        files.readVersion.mockRejectedValueOnce({ isAxiosError: true, message: 'Network Error' });
        await expect(store.loadMonths(['2026-07'])).rejects.toThrow('2026-07');
        expect(store.readAt('2026-07')).toBeNull();
        expect(store.readAt('2026-10')).toBeNull();
    });
    it('reads for a commit only the months the reload at that commit has not read', async () => {
        repository.set('.mory/plans/2026-07.yaml', { content: YAML.stringify({ '2026-07-05': [{ task: A, origin: 'planned' }] }), etag: 'v' });
        files.entries = [{ path: '.mory/plans/2026-07.yaml' }];
        const store = usePlansStore();
        await store.loadMonths(['2026-07']);
        // Set past the stores of the tests before, which would each read their months again.
        files.commitId = 'c2';
        // The store's own reload at the commit, queued before the read for it, which waits for it.
        void store.loadMonths(['2026-07']);
        await store.loadMonthsAt('c2', ['2026-07', '2026-08']);
        const read = () => files.readVersion.mock.calls.map(([path]) => path);
        expect(read()).toEqual(['.mory/plans/2026-07.yaml', '.mory/plans/2026-07.yaml', '.mory/plans/2026-08.yaml']);
        files.readVersion.mockRejectedValueOnce({ isAxiosError: true, message: 'Network Error' });
        await expect(store.loadMonthsAt('c3', ['2026-07'])).rejects.toThrow('2026-07');
        await store.loadMonthsAt('c3', ['2026-07']);
        expect(read()).toHaveLength(5);
        expect(store.readAt('2026-07')).toBe('c2');
    });
    it('keeps what it holds of months a commit leaves as they were', async () => {
        repository.set('.mory/plans/2026-10.yaml', { content: YAML.stringify({ '2026-10-05': [{ task: A, origin: 'planned' }] }), etag: 'october' });
        const store = usePlansStore();
        await store.loadMonths(['2026-10', '2026-11']);
        const { days } = store;
        const [october, november] = [store.months['2026-10'], store.months['2026-11']];
        await store.loadMonths(['2026-10', '2026-11']);
        expect(store.months['2026-10']).toBe(october);
        expect(store.months['2026-11']).toBe(november);
        expect(store.days).toBe(days);
    });
    it('asks moried for each change and draws the months it wrote', async () => {
        const store = usePlansStore();
        const day = '2026-10-05';
        answered({ '2026-10': { [day]: [{ task: A, origin: 'planned' }] } });
        await store.planTask(day, A);
        expect(store.days[day]).toEqual([{ task: A, origin: 'planned' }]);
        answered({ '2026-10': { [day]: [{ task: B, origin: 'interruption', result: 'worked' }, { task: A, origin: 'planned' }] } });
        await store.planTask(day, B, 'interruption', 0);
        answered({ '2026-10': { [day]: [{ task: A, origin: 'planned' }, { task: B, origin: 'interruption', result: 'worked' }] } });
        await store.moveTask(day, day, A, 0);
        answered({ '2026-10': { [day]: [{ task: A, origin: 'planned', result: 'worked' }, { task: B, origin: 'interruption', result: 'worked' }] } });
        await store.recordResult(day, A, 'worked');
        // The plans said so already: moried wrote nothing, and nothing is read again.
        answered({});
        const read = files.readVersion.mock.calls.length;
        await store.recordResult(day, B);
        expect(files.readVersion).toHaveBeenCalledTimes(read);
        answered({ '2026-10': { [day]: [{ task: A, origin: 'planned', result: 'worked' }] } });
        await store.unplanTask(day, B);
        expect(files.changePlans.mock.calls.map(([changes]) => changes)).toEqual([
            [{ kind: 'plan', date: day, task: A, origin: 'planned' }],
            [{ kind: 'plan', date: day, task: B, origin: 'interruption', position: 0 }],
            [{ kind: 'move', from: day, to: day, task: A, position: 0 }],
            [{ kind: 'record', date: day, task: A, result: 'worked' }],
            [{ kind: 'record', date: day, task: B }],
            [{ kind: 'unplan', date: day, task: B }],
        ]);
        expect(store.days[day]).toEqual([{ task: A, origin: 'planned', result: 'worked' }]);
        expect(store.plannedDays(A)).toEqual([day]);
    });
    it('asks for several changes as one, and for them in the order they were made', async () => {
        const store = usePlansStore();
        answered({ '2026-10': { '2026-10-05': [{ task: A, origin: 'planned', result: 'worked' }], '2026-10-06': [{ task: A, origin: 'planned' }] } });
        answered({ '2026-10': { '2026-10-05': [], '2026-10-06': [{ task: A, origin: 'planned' }] } });
        const changes = [
            { kind: 'record', date: '2026-10-05', task: A, result: 'worked' },
            { kind: 'plan', date: '2026-10-06', task: A, origin: 'planned' },
        ] as const;
        await Promise.all([store.change(changes), store.unplanTask('2026-10-05', A)]);
        expect(files.changePlans.mock.calls.map(([asked]) => asked)).toEqual([changes, [{ kind: 'unplan', date: '2026-10-05', task: A }]]);
        expect(store.days['2026-10-05']).toEqual([]);
    });
    it('reads both months a move across a month\'s end wrote', async () => {
        repository.set('.mory/plans/2026-10.yaml', { content: YAML.stringify({ '2026-10-31': [{ task: A, origin: 'planned', result: 'missed' }] }), etag: 'october' });
        const store = usePlansStore();
        await store.loadMonths(['2026-10']);
        answered({ '2026-10': { '2026-10-31': [] }, '2026-11': { '2026-11-01': [{ task: A, origin: 'planned', result: 'missed' }] } });
        await store.moveTask('2026-10-31', '2026-11-01', A, 0);
        expect(files.changePlans).toHaveBeenCalledTimes(1);
        expect(store.days['2026-10-31']).toEqual([]);
        expect(store.days['2026-11-01']).toEqual([{ task: A, origin: 'planned', result: 'missed' }]);
        expect(store.plannedDays(A)).toEqual(['2026-11-01']);
    });
    it('says why moried refused a change, and reads again the plan it was asked about', async () => {
        repository.set('.mory/plans/2026-10.yaml', { content: YAML.stringify({ '2026-10-05': [{ task: A, origin: 'planned' }] }), etag: 'october' });
        const store = usePlansStore();
        await store.loadMonths(['2026-10']);
        // Taken off the day on another device, which this one had not heard of yet.
        refused('This task is not planned on that date.', () => {
            repository.set('.mory/plans/2026-10.yaml', { content: YAML.stringify({ '2026-10-05': [{ task: B, origin: 'planned' }] }), etag: 'external' });
        });
        await expect(store.recordResult('2026-10-05', A, 'worked')).rejects.toThrow('This task is not planned on that date.');
        expect(store.days['2026-10-05']).toEqual([{ task: B, origin: 'planned' }]);
        // A day that is no date names no month to read again, and the refusal is still said.
        refused('Use a valid date in YYYY-MM-DD format.');
        await expect(store.planTask('someday', A)).rejects.toThrow('Use a valid date');
    });
    it('leaves a failure that is no refusal as it is', async () => {
        const store = usePlansStore();
        files.changePlans.mockRejectedValueOnce(new Error('Offline'));
        await expect(store.planTask('2026-10-05', A)).rejects.toThrow('Offline');
        expect(files.readVersion).not.toHaveBeenCalled();
        // The changes after it are still made.
        answered({ '2026-10': { '2026-10-05': [{ task: A, origin: 'planned' }] } });
        await store.planTask('2026-10-05', A);
        expect(store.plannedDays(A)).toEqual(['2026-10-05']);
        await expect(store.loadMonths(['../../bad'])).rejects.toThrow();
    });
    it('reads every other month when one does not read, and refuses only that one', async () => {
        repository.set('.mory/plans/2026-07.yaml', { content: '2026-07-05: invalid', etag: 'bad' });
        repository.set('.mory/plans/2026-08.yaml', { content: YAML.stringify({ '2026-08-05': [{ task: A, origin: 'planned' }] }), etag: 'august' });
        files.entries = [{ path: '.mory/plans/2026-07.yaml' }, { path: '.mory/plans/2026-13.yaml' }, { path: '.mory/plans/2026-08.yaml' }];
        const store = usePlansStore();
        await expect(store.loadAll()).rejects.toThrow('2026-07');
        expect(store.plannedDays(A)).toEqual(['2026-08-05']);
        expect(Object.keys(store.errors)).toEqual(['2026-07']);
        await expect(store.loadMonths(['2026-07', '2026-08'])).rejects.toThrow('2026-07');
    });
    it('keeps showing a month that could not be fetched', async () => {
        repository.set('.mory/plans/2026-09.yaml', { content: YAML.stringify({ '2026-09-30': [{ task: A, origin: 'planned' }] }), etag: 'september' });
        files.entries = [{ path: '.mory/plans/2026-09.yaml' }];
        const store = usePlansStore();
        await store.loadAll();
        files.readVersion.mockRejectedValueOnce(new Error('Network Error'));
        await expect(store.loadAll()).rejects.toThrow('Network Error');
        // Its file may well be unchanged, so what was last read of it is still shown.
        expect(store.plannedDays(A)).toEqual(['2026-09-30']);
    });
    it('collects as moried collects, and names the months it left out', async () => {
        repository.set('.mory/plans/2026-08.yaml', { content: '2026-08-05: invalid', etag: 'bad' });
        repository.set('.mory/plans/2026-09.yaml', { content: YAML.stringify({ '2026-09-30': [{ task: A, origin: 'planned' }] }), etag: 'september' });
        const store = usePlansStore();
        const collected: Record<string, MonthPlan> = {
            '2026-09': { '2026-09-30': [{ task: A, origin: 'planned', result: 'missed' }] },
            '2026-10': { '2026-10-04': [{ task: A, origin: 'planned' }] },
        };
        answered(collected, ['2026-08']);
        await expect(store.collect('2026-10-04')).rejects.toThrow('Left out 2026-08, which could not be read, and collected undone tasks from the other months. Collect again once it reads.');
        expect(files.changePlans.mock.calls).toEqual([[[{ kind: 'collect', today: '2026-10-04' }]]]);
        // What was collected is drawn all the same, the month it came from with it.
        expect(store.days['2026-09-30']).toEqual(collected['2026-09']['2026-09-30']);
        expect(store.days['2026-10-04']).toEqual(collected['2026-10']['2026-10-04']);
        expect(store.missedCount(A)).toBe(1);
        answered({});
        await store.collect('2026-10-04');
    });
});
