<!-- Saves a search of the task tree under a name, or changes or deletes one saved, in
     `.mory/tasks.yaml`. It stays open, saying why, when the file refuses the change, and asks once
     more before deleting, in itself rather than in a browser dialog. -->
<template>
    <v-dialog
        v-bind:model-value="open"
        v-bind:persistent="busy"
        max-width="500"
        v-on:update:model-value="!$event && close()"
    >
        <v-card v-bind:title="editing === undefined ? 'Save search' : 'Edit saved search'">
            <v-form v-on:submit.prevent="save">
                <v-card-text>
                    <v-text-field
                        v-model="name"
                        label="Name"
                        v-bind:disabled="busy"
                        v-bind:error-messages="nameError"
                        autofocus
                    />
                    <v-text-field
                        v-model="query"
                        label="Search for"
                        placeholder="Words or #tags"
                        hint="Words its title holds and #tags it carries; -#tags leave out what carries them, with all under it"
                        persistent-hint
                        v-bind:disabled="busy"
                        v-bind:error-messages="queryError"
                    />
                    <v-alert
                        v-if="failure !== null"
                        type="error"
                        variant="tonal"
                        class="mt-4"
                    >
                        {{ failure }}
                    </v-alert>
                    <v-alert
                        v-if="confirming"
                        type="warning"
                        variant="tonal"
                        class="mt-4"
                    >
                        Delete the saved search “{{ editing?.name }}”? The tasks it finds are left as they are.
                    </v-alert>
                </v-card-text>
                <v-card-actions v-if="confirming">
                    <v-spacer />
                    <v-btn
                        v-bind:disabled="busy"
                        v-on:click="confirming = false"
                    >
                        Keep it
                    </v-btn>
                    <v-btn
                        color="error"
                        v-bind:loading="busy"
                        v-on:click="remove"
                    >
                        Delete
                    </v-btn>
                </v-card-actions>
                <v-card-actions v-else>
                    <v-btn
                        v-if="editing !== undefined"
                        color="error"
                        v-bind:disabled="busy"
                        v-on:click="confirming = true"
                    >
                        Delete
                    </v-btn>
                    <v-spacer />
                    <v-btn
                        v-bind:disabled="busy"
                        v-on:click="close"
                    >
                        Cancel
                    </v-btn>
                    <v-btn
                        type="submit"
                        color="primary"
                        v-bind:loading="busy"
                        v-bind:disabled="nameError !== undefined || queryError !== undefined"
                    >
                        Save
                    </v-btn>
                </v-card-actions>
            </v-form>
        </v-card>
    </v-dialog>
</template>

<script lang="ts" setup>
import { computed, ref, watch } from 'vue';

import { useFailureNotice } from '@/composables/failureNotice';
import type { SavedSearch } from '@/saved-searches';
import { useTaskSettingsStore } from '@/stores/taskSettings';
import { isQueryEmpty, parseTaskQuery } from '@/task-tree-filter';

const props = defineProps<{
    // The search saved to change, or none to save a new one.
    editing?: SavedSearch;
    // What a new one searches for, as the tree's field holds it.
    initialQuery?: string;
}>();

const emit = defineEmits<{
    // The search as saved, and the name it had, if it had one.
    (e: 'saved', search: SavedSearch, before: string | undefined): void;
    (e: 'removed', name: string): void;
}>();

const open = defineModel<boolean>({ required: true });

const taskSettings = useTaskSettingsStore();

const name = ref('');
const query = ref('');
const busy = ref(false);
const failure = ref<string | null>(null);
// The dialog waits for a change it was asked for, but goes with the task view, left meanwhile.
const { tellFailure, isLeft } = useFailureNotice((message) => {
    failure.value = message;
});
// Whether Delete has been pressed once, and waits to be pressed again.
const confirming = ref(false);

// Filled afresh on each opening, so nothing typed into the last one is left behind.
watch(open, (isOpen) => {
    if (isOpen) {
        name.value = props.editing?.name ?? '';
        query.value = props.editing?.query ?? props.initialQuery ?? '';
        failure.value = null;
        confirming.value = false;
    }
}, { immediate: true });

// A name another search has is refused before it is sent, as the file would refuse it. Not while a
// save is under way, nor once it has closed the dialog: the list holds the name as soon as it is
// written, and the dialog would say it is taken as it fades out.
const nameError = computed<string | undefined>(() => {
    if (busy.value || !open.value) {
        return undefined;
    }
    const trimmed = name.value.trim();
    if (trimmed === '') {
        return 'Give it a name.';
    }
    if (trimmed !== props.editing?.name && taskSettings.savedSearches.some((search) => search.name === trimmed)) {
        return 'Another search is saved under this name.';
    }
    return undefined;
});

const queryError = computed<string | undefined>(() => isQueryEmpty(parseTaskQuery(query.value)) ? 'Give it words or #tags to search for.' : undefined);

function close() {
    if (!busy.value) {
        open.value = false;
    }
}

async function run(change: () => Promise<void>, asked: string, typed?: string) {
    // A button loading still takes Enter while it has the focus, as a key held down repeats it, and
    // a second write of the change would be refused for the first, or end the wait while it runs.
    if (busy.value) {
        return;
    }
    busy.value = true;
    failure.value = null;
    try {
        await change();
        open.value = false;
    }
    catch (error) {
        const why = error instanceof Error ? error.message : String(error);
        // The dialog says what it is of itself, and the app does not.
        tellFailure(isLeft() ? `Could not ${asked}: ${why}` : why, isLeft() ? typed : undefined);
    }
    finally {
        busy.value = false;
    }
}

function save() {
    if (confirming.value || nameError.value !== undefined || queryError.value !== undefined) {
        return;
    }
    // As the field would search for it: its words one space apart.
    const search = { name: name.value.trim(), query: query.value.trim().split(/\s+/u).join(' ') };
    const before = props.editing?.name;
    void run(async () => {
        await taskSettings.editSavedSearches(before === undefined ? { kind: 'add', search } : { kind: 'update', name: before, search });
        emit('saved', search, before);
    }, `save the search "${search.name}"`, search.query);
}

function remove() {
    const before = props.editing?.name;
    if (before === undefined) {
        return;
    }
    void run(async () => {
        await taskSettings.editSavedSearches({ kind: 'remove', name: before });
        emit('removed', before);
    }, `delete the search "${before}"`);
}
</script>
