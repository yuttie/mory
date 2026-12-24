// Utilities
import { ref, computed, watch } from 'vue';
import type { Ref } from 'vue';
import { defineStore } from 'pinia';

import { useLocalStorage } from '@/composables/localStorage';
import { endEventAlarms, watchEventAlarms } from '@/event-alarms';
import { connectServiceWorker } from '@/service-worker';
import { provideSession } from '@/signed-in';
import { useFilesStore } from '@/stores/files';
import { useZoneStore } from '@/stores/zone';

import * as api from '@/api';

export const useAppStore = defineStore('app', () => {
    // States
    const token = useLocalStorage<string | null>('token', null);
    // Whether what was opened with a session is still there: from a login until the reader signs out,
    // through the session's expiring, which leaves it for them to go on with.
    const hasBegun = ref(token.value !== null);
    const loginCallbacks: Ref<(() => void)[]> = ref([]);
    const isLoggingIn = ref(false);
    const loginError: Ref<null | string> = ref(null);
    const serviceWorkerConfigured = connectServiceWorker(token);
    watchEventAlarms(token);
    const zones = useZoneStore();
    const draggingViewerContent = ref(false);
    // How many mounted views are showing their own controls in the app bar, through <AppBarContent>.
    // While any is, the app bar leaves out its generic title.
    const appBarClaims = ref(0);
    // What came once the text it was for had been left or changed, for the app to say so over
    // whatever is shown by then, as the view that asked may be gone. `content` is what would be lost.
    const lateAnswers: Ref<{ id: number; message: string; content?: string }[]> = ref([]);
    let lateAnswersTold = 0;

    // Getters
    const hasToken = computed(() => !!token.value);

    // Actions
    function tellLate(message: string, content?: string) {
        lateAnswersTold += 1;
        lateAnswers.value.push({ id: lateAnswersTold, message, content });
    }

    // By which it is, not the first there: a second press of the button that let one go, or one while
    // it was being copied, would otherwise take the next with it, unseen.
    function letGoOfLateAnswer(id: number) {
        lateAnswers.value = lateAnswers.value.filter((answer) => answer.id !== id);
    }

    function invalidateToken(callback: () => void) {
        loginCallbacks.value.push(callback);

        // Delete the token and let a user to login again, over what they have open.
        token.value = null;
        void useFilesStore().clearPersisted();
    }

    function login(username: string, password: string) {
        isLoggingIn.value = true;

        api.login(
            username,
            password,
        ).then(res => {
            token.value = res.data;

            isLoggingIn.value = false;
            loginError.value = null;
        }).catch(_error => {
            isLoggingIn.value = false;
            loginError.value = "Incorrect username or password";
        });
    }

    // Signing out on purpose ends this browser's event alarms. A session that expires, in
    // `invalidateToken`, keeps them.
    async function signOut() {
        await endEventAlarms().catch((error) => {
            console.warn('Failed to unsubscribe from event alarms:', error);
        });
        logout();
    }

    function logout() {
        // Delete the current token
        token.value = null;
        hasBegun.value = false;

        // The cached listing describes a private repository, so it must not outlive the
        // session that fetched it.
        useFilesStore().clear();
    }

    provideSession({
        token: () => token.value,
        renew: () => new Promise((resolve) => {
            invalidateToken(resolve);
        }),
    });

    // Watchers
    // moried's zone, asked whenever there is a session, since moried refuses the question without
    // one. After the flush, so that `useLocalStorage` has stored the token `getAxios()` reads.
    watch(token, (value) => {
        if (value !== null) {
            hasBegun.value = true;
            void zones.load();
        }
    }, { immediate: true, flush: 'post' });
    // Retries what failed for want of a token once the page has one again, from a login here or
    // in another tab. After the flush, so that `useLocalStorage` has stored the token that
    // `getAxios()` reads.
    watch(token, (newToken, oldToken) => {
        if (oldToken === null && newToken !== null) {
            for (const callback of loginCallbacks.value.splice(0)) {
                callback();
            }
        }
    }, { flush: 'post' });

    return {
        // States
        token,
        hasBegun,
        loginCallbacks,
        isLoggingIn,
        loginError,
        serviceWorkerConfigured,
        draggingViewerContent,
        appBarClaims,
        lateAnswers,
        // Getters
        hasToken,
        // Actions
        tellLate,
        letGoOfLateAnswer,
        invalidateToken,
        login,
        signOut,
        logout,
    };
});
