import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { Table, TableChanged } from '@/tables';

const mocks = vi.hoisted(() => ({
    api: { getTable: vi.fn() },
    files: { changeTable: vi.fn() },
    kept: new Map<string, unknown>(),
    app: undefined as unknown as { hasBegun: boolean },
}));
vi.mock('@/api', async (original) => ({ ...await original<object>(), ...mocks.api }));
vi.mock('@/stores/files', () => ({ useFilesStore: () => mocks.files }));
vi.mock('@/stores/app', async () => {
    const { reactive } = await import('vue');
    mocks.app = reactive({ hasBegun: true });
    return { useAppStore: () => mocks.app };
});
vi.mock('@/idb', () => ({
    TABLE_KEY_PREFIX: 'table:',
    readRecord: async (key: string) => mocks.kept.get(key) ?? null,
    writeRecord: async (key: string, value: unknown) => void mocks.kept.set(key, value),
    deleteRecord: async (key: string) => void mocks.kept.delete(key),
}));

import { useTablesStore } from '@/stores/tables';

function table(version: string, rows: string[][]): Table {
    return {
        note: 'a.md', csv: 'a.csv', title: null, version, key: null, rows, problems: [], problem_count: 0, views: [], actions: [], row_actions: [],
        columns: [{ name: 'x', type: 'text', required: false, declared: true }],
    };
}

function refusal(status: number, data = ''): Error {
    return Object.assign(new Error(`status ${status}`), { isAxiosError: true, response: { status, data } });
}

const answered = (version: string, rows: string[][]) => ({ table: table(version, rows), etag: version });
const changed: TableChanged = { commit: 'c', version: 'v2', others: [], notes: [] };

beforeEach(() => {
    vi.stubGlobal('window', new EventTarget());
    setActivePinia(createPinia());
    mocks.kept.clear();
    mocks.api.getTable.mockReset();
    mocks.files.changeTable.mockReset();
    mocks.app.hasBegun = true;
});

describe('reading', () => {
    it('shows what the browser kept until moried answers, and names its version', async () => {
        mocks.kept.set('table:a.csv', { table: table('v1', [['1']]), etag: 'v1' });
        let answer!: (value: unknown) => void;
        mocks.api.getTable.mockReturnValue(new Promise((resolve) => {
            answer = resolve;
        }));
        const store = useTablesStore();
        const read = store.load('a.md');
        await vi.waitFor(() => expect(mocks.api.getTable).toHaveBeenCalledWith('a.csv', 'v1', table('v1', [['1']])));
        expect(store.of('a.md').table?.rows).toEqual([['1']]);
        answer({ table: null, etag: 'v1' });
        await read;
        expect(store.of('a.csv').table?.rows).toEqual([['1']]);
    });

    it('keeps what it shows when moried cannot be reached, and not where the table is gone', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValueOnce(answered('v1', [['1']]));
        await store.load('a.csv');
        mocks.api.getTable.mockRejectedValueOnce(new Error('Network Error'));
        await store.load('a.csv');
        expect(store.of('a.csv')).toMatchObject({ table: { version: 'v1' }, error: 'Error: Network Error' });
        mocks.api.getTable.mockRejectedValueOnce(refusal(409, 'It does not read.'));
        await store.load('a.csv');
        expect(store.of('a.csv')).toMatchObject({ table: null, error: 'It does not read.' });
        mocks.api.getTable.mockRejectedValueOnce(refusal(404));
        await store.load('a.csv');
        expect(store.of('a.csv')).toMatchObject({ table: null, error: null, missing: true });
    });

    it('shows a table that is gone no more from what the browser kept of it', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValueOnce(answered('v1', [['1']]));
        await store.load('a.csv');
        mocks.api.getTable.mockRejectedValueOnce(refusal(404));
        await store.load('a.csv');
        mocks.api.getTable.mockRejectedValueOnce(new Error('Network Error'));
        await store.load('a.csv');
        expect(store.of('a.csv').table).toBeNull();
    });

    it('drops what is held as the session ends', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValueOnce(answered('v1', [['1']]));
        await store.load('a.csv');
        mocks.app.hasBegun = false;
        expect(store.of('a.csv').table).toBeNull();
    });
});

describe('adding', () => {
    it('shows each row at once, and sends one after another, each of the table as the last left it', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValueOnce(answered('v1', []));
        await store.load('a.csv');
        mocks.files.changeTable.mockResolvedValue(changed);
        mocks.api.getTable.mockResolvedValueOnce(answered('v2', [['1']])).mockResolvedValueOnce(answered('v3', [['1'], ['2']]));
        const one = store.add('a.csv', { x: '1' });
        const two = store.add('a.csv', { x: '2' });
        expect(store.of('a.csv').adding).toEqual([{ x: '1' }, { x: '2' }]);
        await one;
        expect(store.of('a.csv').adding).toEqual([{ x: '2' }]);
        await two;
        expect(mocks.files.changeTable.mock.calls.map(([, version]) => version)).toEqual(['v1', 'v2']);
        expect(store.of('a.csv')).toMatchObject({ adding: [], table: { rows: [['1'], ['2']] } });
    });

    it('takes a row refused away, says why, and goes on with the next', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValue(answered('v1', []));
        await store.load('a.csv');
        mocks.files.changeTable.mockRejectedValueOnce(refusal(409, 'x is required.')).mockResolvedValueOnce(changed);
        const one = store.add('a.csv', { x: '' });
        const two = store.add('a.csv', { x: '2' });
        await expect(one).rejects.toThrow('x is required.');
        await two;
        expect(store.of('a.csv').adding).toEqual([]);
    });

    it('names the version the change before left where the read after it failed, and shows its row', async () => {
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValueOnce(answered('v1', [['5']]));
        await store.load('a.csv');
        mocks.api.getTable.mockRejectedValue(new Error('Network Error'));
        mocks.files.changeTable.mockResolvedValueOnce(changed)
            .mockResolvedValueOnce({ ...changed, version: 'v3' })
            .mockResolvedValueOnce({ ...changed, version: 'v4' });
        const made = store.of('a.csv').table!;
        await store.add('a.csv', { x: '10' });
        await store.add('a.csv', { x: '10' });
        expect(store.of('a.csv')).toMatchObject({ table: { version: 'v1' }, adding: [{ x: '10' }, { x: '10' }] });
        // Its places are of the version it was read as, which another would name other rows by.
        await store.change(made, [{ kind: 'update', row: 0, values: { x: '6' } }]);
        mocks.api.getTable.mockReset();
        mocks.api.getTable.mockResolvedValue(answered('v5', [['6'], ['10'], ['10'], ['10']]));
        mocks.files.changeTable.mockResolvedValue({ ...changed, version: 'v5' });
        await store.add('a.csv', { x: '10' });
        expect(store.of('a.csv')).toMatchObject({ table: { version: 'v5' }, adding: [] });
        await store.add('a.csv', { x: '11' });
        expect(mocks.files.changeTable.mock.calls.map(([, version]) => version)).toEqual(['v1', 'v2', 'v1', 'v4', 'v5']);
    });

    it('asks before the page is left for as long as a change is on its way', async () => {
        const asks = () => !window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
        const store = useTablesStore();
        mocks.api.getTable.mockResolvedValue(answered('v1', []));
        await store.load('a.csv');
        let answer!: (value: TableChanged) => void;
        mocks.files.changeTable.mockReturnValueOnce(new Promise<TableChanged>((resolve) => {
            answer = resolve;
        })).mockRejectedValueOnce(refusal(409, 'x is required.'));
        expect(asks()).toBe(false);
        const one = store.add('a.csv', { x: '1' });
        const two = store.add('a.csv', { x: '' });
        expect(asks()).toBe(true);
        answer(changed);
        await one;
        expect(asks()).toBe(true);
        await expect(two).rejects.toThrow('x is required.');
        expect(asks()).toBe(false);
    });
});
