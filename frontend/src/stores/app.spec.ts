import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { nextTick } from 'vue';

const files = vi.hoisted(() => ({ clear: vi.fn(), clearPersisted: vi.fn() }));
// What the browser holds of the token as the page loads.
const stored = vi.hoisted(() => ({ token: null as string | null }));
vi.mock('@/composables/localStorage', async () => {
    const { ref } = await import('vue');
    return { useLocalStorage: () => ref(stored.token) };
});
vi.mock('@/stores/files', () => ({ useFilesStore: () => files }));
vi.mock('@/stores/zone', () => ({ useZoneStore: () => ({ load: vi.fn() }) }));
vi.mock('@/event-alarms', () => ({ endEventAlarms: () => Promise.resolve(), watchEventAlarms: vi.fn() }));
vi.mock('@/service-worker', () => ({ connectServiceWorker: () => Promise.resolve() }));
vi.mock('@/api', () => ({ login: () => Promise.resolve({ data: 'renewed' }) }));

import { AxiosError } from 'axios';

import { whileSignedIn } from '@/signed-in';
import { useAppStore } from '@/stores/app';

function loadPage(token: string | null): ReturnType<typeof useAppStore> {
    stored.token = token;
    setActivePinia(createPinia());
    return useAppStore();
}

beforeEach(() => {
    files.clear.mockClear();
    files.clearPersisted.mockClear();
});

describe('the session', () => {
    it('begins with a login, and with a token there already', async () => {
        const app = loadPage(null);
        expect(app.hasBegun).toBe(false);
        app.login('reader', 'secret');
        await vi.waitFor(() => expect(app.hasBegun).toBe(true));

        expect(loadPage('kept').hasBegun).toBe(true);
    });

    it('leaves what is open as it is on expiring, and goes on with it after a login', async () => {
        const app = loadPage('kept');
        const again = vi.fn();
        app.invalidateToken(again);
        await nextTick();
        expect(app.hasToken).toBe(false);
        expect(app.hasBegun).toBe(true);
        expect(files.clearPersisted).toHaveBeenCalledTimes(1);
        expect(files.clear).not.toHaveBeenCalled();
        expect(again).not.toHaveBeenCalled();
        app.login('reader', 'secret');
        await vi.waitFor(() => expect(again).toHaveBeenCalledTimes(1));
    });

    // As every write of the files store is asked for.
    it('has what was refused as it expired asked for again after a login', async () => {
        const app = loadPage('kept');
        const ask = vi.fn(async () => {
            if (app.token !== 'renewed') {
                throw new AxiosError('Expired', undefined, undefined, undefined, { status: 401 } as AxiosError['response']);
            }
            return 'saved';
        });
        const saving = whileSignedIn(ask);
        await vi.waitFor(() => expect(app.hasToken).toBe(false));
        app.login('reader', 'secret');
        await expect(saving).resolves.toBe('saved');
        expect(ask).toHaveBeenCalledTimes(2);
    });

    it('forgets everything as the reader signs out', async () => {
        const app = loadPage('kept');
        await app.signOut();
        expect(app.hasToken).toBe(false);
        expect(app.hasBegun).toBe(false);
        expect(files.clear).toHaveBeenCalledTimes(1);
    });
});
