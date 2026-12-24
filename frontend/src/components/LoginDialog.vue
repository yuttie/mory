<template>
    <!-- A dialog of Vuetify's, so that it comes over one left open as the session expired: anything
         less lies under that one, which keeps the focus from the fields here as well. Going back is
         let through, as it is without a dialog. Vuetify draws what opens later over what is open, so
         without a z-index of its own it would lie under a dialog the address opens after it, as
         going forward to a task's does. -->
    <v-dialog
        model-value
        persistent
        fullscreen
        no-click-animation
        v-bind:scrim="false"
        v-bind:transition="false"
        v-bind:close-on-back="false"
        aria-label="Login"
        class="login-dialog"
        style="z-index: 9000;"
    >
        <div
            ref="formEl"
            class="form"
        >
            <v-alert
                v-show="appStore.loginError"
                type="error"
            >
                {{ appStore.loginError }}
            </v-alert>
            <v-icon class="mx-auto">
                {{ mdiLock }}
            </v-icon>
            <h2>Login</h2>
            <form>
                <v-text-field
                    ref="usernameField"
                    v-model="username"
                    label="Username"
                    name="username"
                    autocomplete="username"
                    type="text"
                    variant="outlined"
                    v-on:keydown.enter="appStore.login(username, password)"
                />
                <v-text-field
                    v-model="password"
                    label="Password"
                    name="password"
                    autocomplete="current-password"
                    type="password"
                    variant="outlined"
                    v-on:keydown.enter="appStore.login(username, password)"
                />
                <v-btn
                    v-bind:loading="appStore.isLoggingIn"
                    color="primary"
                    block
                    v-on:click="appStore.login(username, password)"
                >
                    Login
                </v-btn>
            </form>
        </div>
    </v-dialog>
</template>

<script lang="ts" setup>
import { nextTick, onMounted, onUnmounted, useTemplateRef } from 'vue';

import { mdiLock } from '@mdi/js';

import { useAppStore } from '@/stores/app';

// Kept by the app, so that a login after the session expires has them filled in.
const username = defineModel<string>('username', { required: true });
const password = defineModel<string>('password', { required: true });

const appStore = useAppStore();

const formEl = useTemplateRef<HTMLElement>('formEl');
const usernameField = useTemplateRef<{ focus: () => void }>('usernameField');

// Where the reader was as the session expired, to go on from after the login.
const leftAt = document.activeElement;

onMounted(() => {
    document.addEventListener('focusin', keepFocus);
    // At once, rather than once the field is seen on screen, which Vuetify's `autofocus` waits for: it
    // would take the focus back from a reader who has gone on to the next field.
    usernameField.value?.focus();
});

onUnmounted(async () => {
    document.removeEventListener('focusin', keepFocus);
    await nextTick();
    if (document.activeElement === document.body && leftAt instanceof HTMLElement && leftAt.isConnected) {
        leftAt.focus({ preventScroll: true });
    }
});

// Whatever is under the login leaves the focus to it. A dialog still opening as the login came takes
// it once it has opened, as Vuetify's do, not knowing of the one over it.
function keepFocus(event: FocusEvent): void {
    const { target, relatedTarget } = event;
    if (!(target instanceof Element) || !isUnderLogin(target)) {
        return;
    }
    if (relatedTarget instanceof HTMLElement && formEl.value?.contains(relatedTarget)) {
        relatedTarget.focus();
    }
    else {
        usernameField.value?.focus();
    }
}

// Not what is drawn over the login, by its z-index, as the question about leaving a note is where the
// reader goes back from it; nor what is no part of the app, such as what a password manager draws.
function isUnderLogin(element: Element): boolean {
    if (element.closest('#app, .v-overlay-container') === null) {
        return false;
    }
    const overlay = element.closest('.v-overlay');
    const login = formEl.value?.closest('.v-overlay');
    if (overlay === null || !login) {
        return true;
    }
    return Number(getComputedStyle(overlay).zIndex) < Number(getComputedStyle(login).zIndex);
}
</script>

<style scoped lang="scss">
.login-dialog {
    // The lock is the screen's illustration rather than an icon in a row, so it is drawn at the
    // size this screen wants it.
    .v-icon {
        font-size: 2rem;
    }

    backdrop-filter: blur(16px);
    color: rgb(var(--v-theme-on-background));
    text-align: center;

    :deep(.v-overlay__content) {
        display: flex;
        flex-direction: column;

        &::before,
        &::after {
            content: '';
            flex: 1 1 0;
        }
    }

    .form {
        width: calc(100% - 20px);
        max-width: 400px;
        margin: 0 auto;
        padding: 2em;

        display: flex;
        flex-direction: column;

        & > * {
            margin-top: 1em;
        }

        button {
            padding: 0.5em 1em;
        }
    }
}
</style>

<!-- Not scoped: what a view tells of meanwhile is drawn over the login, or it would be gone unread by
     the time the reader has logged in. -->
<style lang="scss">
.v-overlay-container:has(.login-dialog) .v-snackbar {
    z-index: 9020 !important;
}
</style>
