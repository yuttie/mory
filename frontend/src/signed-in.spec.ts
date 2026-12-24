import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { AxiosError } from 'axios';

const app = vi.hoisted(() => ({
    token: 'first' as string | null,
    waiting: [] as (() => void)[],
    logins: 0,
    logIn(token: string): void {
        app.token = token;
        for (const callback of app.waiting.splice(0)) {
            callback();
        }
    },
}));
vi.mock('@/idb', () => ({ clearEntries: vi.fn(), readCacheBase: vi.fn(), applyEntryDelta: vi.fn(), readEntriesAt: vi.fn(), readEntryAt: vi.fn(), replaceEntries: vi.fn() }));
// Each file read or changed, refused until the reader has logged in again.
const api = vi.hoisted(() => {
    const answers: Record<string, unknown> = {
        getFile: { content: '# A', etag: 'v1' },
        getNote: { data: '# A' },
        saveFileChecked: 'v2',
        saveNoteChecked: { version: 'v2', content: '# A' },
        addNote: undefined,
        renameNote: [['a.md', 'b.md']],
        moveNote: [['a.md', 'b/a.md']],
        moveTask: [['.tasks/a.md', '.tasks/b/a.md']],
        changePlans: { commit: 'C2' },
        deleteNote: { data: true },
        changeTask: { commit: 'C2' },
        createTasks: { commit: 'C2' },
        deleteTask: undefined,
    };
    return { answers, asked: [] as string[] };
});
// An upload is apart from them, asked for once something smaller has been answered.
const uploading = vi.hoisted(() => ({ getHeadCommitId: 'C1', uploadFiles: { data: [['file', 'success', null]] } }));
vi.mock('@/api', () => Object.fromEntries(Object.entries({ ...api.answers, ...uploading }).map(([name, answer]) => [name, async () => {
    api.asked.push(`${name} as ${app.token}`);
    if (app.token !== 'second') {
        throw refused(401);
    }
    return answer;
}])));

import { useFilesStore } from '@/stores/files';
import { provideSession, whileSignedIn } from '@/signed-in';

function refused(status: number): AxiosError {
    return new AxiosError('Refused', undefined, undefined, undefined, { status } as AxiosError['response']);
}

beforeEach(() => {
    app.token = 'first';
    app.waiting = [];
    app.logins = 0;
    api.asked = [];
    setActivePinia(createPinia());
    provideSession({
        token: () => app.token,
        renew: () => new Promise((resolve) => {
            app.logins += app.token === null ? 0 : 1;
            app.token = null;
            app.waiting.push(resolve);
        }),
    });
});

describe('whileSignedIn', () => {
    it('asks again after the login, as often as the session has expired', async () => {
        const ask = vi.fn(async () => {
            if (app.token !== 'third') {
                throw refused(401);
            }
            return 'done';
        });
        const asking = whileSignedIn(ask);
        await vi.waitFor(() => expect(app.waiting).toHaveLength(1));
        expect(ask).toHaveBeenCalledTimes(1);
        app.logIn('second');
        await vi.waitFor(() => expect(app.waiting).toHaveLength(1));
        app.logIn('third');
        await expect(asking).resolves.toBe('done');
        expect(ask).toHaveBeenCalledTimes(3);
        expect(app.logins).toBe(2);
    });

    it('asks for no login where the reader has logged in since it asked', async () => {
        let refuse!: (error: unknown) => void;
        const ask = vi.fn()
            .mockImplementationOnce(() => new Promise((_resolve, reject) => {
                refuse = reject;
            }))
            .mockResolvedValueOnce('done');
        const asking = whileSignedIn(ask);
        app.logIn('second');
        refuse(refused(401));
        await expect(asking).resolves.toBe('done');
        expect(app.logins).toBe(0);
        expect(app.token).toBe('second');
    });

    it('waits for the login another request asked for', async () => {
        const answers = [Promise.reject(refused(401)), Promise.reject(refused(401)), Promise.resolve('done'), Promise.resolve('done')];
        const asking = [0, 1].map(() => whileSignedIn(() => answers.shift()!));
        await vi.waitFor(() => expect(app.waiting).toHaveLength(2));
        app.logIn('second');
        await expect(Promise.all(asking)).resolves.toEqual(['done', 'done']);
        expect(app.logins).toBe(1);
    });

    it('leaves any other failure to who asked', async () => {
        for (const failure of [refused(412), refused(500), new AxiosError('Network Error'), new Error('Not of the network')]) {
            await expect(whileSignedIn(() => Promise.reject(failure))).rejects.toBe(failure);
        }
        expect(app.logins).toBe(0);
    });
});

describe('the files store, where the session has expired', () => {
    const files = () => useFilesStore();
    const requests: Record<string, () => Promise<unknown>> = {
        getFile: () => files().readVersion('a.md'),
        getNote: () => files().read('a.md'),
        saveFileChecked: () => files().writeChecked('.mory/tasks.yaml', '', 'v1'),
        saveNoteChecked: () => files().writeNote('a.md', '# A', 'v1'),
        addNote: () => files().write('.mory/default_config.yaml', ''),
        renameNote: () => files().rename('a.md', 'b.md'),
        moveNote: () => files().moveNote('a.md', 'b'),
        moveTask: () => files().moveTask('.tasks/a.md', null),
        changePlans: () => files().changePlans([]),
        deleteNote: () => files().remove('a.md'),
        changeTask: () => files().changeTask('.tasks/a.md', 'v1', {}),
        createTasks: () => files().createTasks([]),
        deleteTask: () => files().removeTask('.tasks/a.md'),
    };
    it('is asked for each of them below', () => {
        expect(Object.keys(requests)).toEqual(Object.keys(api.answers));
    });
    for (const [name, request] of Object.entries(requests)) {
        it(`asks for ${name} again after the login`, async () => {
            const asking = request();
            await vi.waitFor(() => expect(app.waiting).toHaveLength(1));
            app.logIn('second');
            await asking;
            expect(api.asked).toEqual([`${name} as first`, `${name} as second`]);
        });
    }

    it('asks for no login for a file read quietly', async () => {
        await expect(files().readVersion('a.md', undefined, true)).rejects.toMatchObject({ response: { status: 401 } });
        expect(app.logins).toBe(0);
        expect(api.asked).toEqual(['getFile as first']);
    });

    it('sends an upload only once the session is known to hold', async () => {
        const uploaded = files().upload(new FormData());
        await vi.waitFor(() => expect(app.waiting).toHaveLength(1));
        app.logIn('second');
        await expect(uploaded).resolves.toEqual([['file', 'success', null]]);
        expect(api.asked).toEqual(['getHeadCommitId as first', 'getHeadCommitId as second', 'uploadFiles as second']);
    });

    // Its reader can leave the note under the login and come back to it.
    it('reads a note only once the save of it that waits for the login is made', async () => {
        const saving = files().writeNote('a.md', '# A', 'v1');
        await vi.waitFor(() => expect(app.waiting).toHaveLength(1));
        const reading = files().readVersion('a.md');
        app.logIn('second');
        await Promise.all([saving, reading]);
        expect(api.asked).toEqual(['saveNoteChecked as first', 'saveNoteChecked as second', 'getFile as second']);
        await files().readVersion('a.md');
        expect(api.asked).toHaveLength(4);
    });
});
