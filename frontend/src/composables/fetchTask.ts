import { ref, watch, onMounted } from 'vue';
import type { Ref } from 'vue';

import { type Task, getTask } from '@/api/task';
import { whileSignedIn } from '@/signed-in';

export function useFetchTask(taskPath: Ref<string>) {
    const task = ref<Task | undefined | null>(null);
    const loading = ref(false);
    const error = ref<unknown>(null);

    let current = 0;  // Prevents race conditions

    // No note at the path is no error: it is a task still to be written there.
    const fail = (e: unknown) => {
        if ((e as { response?: { status?: number } } | null)?.response?.status === 404) {
            task.value = undefined;
        }
        else {
            error.value = e;
        }
    };

    const load = async () => {
        const req = ++current;
        task.value = null;
        loading.value = true;
        error.value = null;

        try {
            const [_etag, data] = await whileSignedIn(() => getTask(taskPath.value));
            if (req === current) {
                task.value = data;
            }
        }
        catch (e) {
            if (req === current) {
                fail(e);
            }
        }
        finally {
            if (req === current) {
                loading.value = false;
            }
        }
    };

    // Reads the note again keeping the task read before until it lands, for a reader still showing
    // it: after a save it is the same note, and none meanwhile would blank the form. Resolves to
    // whether it landed, which another path meanwhile prevents, and throws as the read does.
    const reread = async (): Promise<boolean> => {
        const req = ++current;
        try {
            const [_etag, data] = await whileSignedIn(() => getTask(taskPath.value));
            if (req !== current) {
                return false;
            }
            task.value = data;
            error.value = null;
            return true;
        }
        catch (e) {
            if (req !== current) {
                return false;
            }
            // In place of a read that had blanked the task already, it fails as that one would,
            // or a note there would be offered as a new task to write over it.
            if (task.value === null) {
                fail(e);
            }
            throw e;
        }
        finally {
            // In place of a read still running, it ends that one's loading too.
            if (req === current) {
                loading.value = false;
            }
        }
    };

    onMounted(load);
    watch(taskPath, load, { immediate: true });

    const refresh = () => load();

    return { task, loading, error, refresh, reread };
}
