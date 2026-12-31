<!-- Every table: the notes that declare one. -->
<template>
    <div id="tables">
        <AppBarContent>
            <v-toolbar-title class="ms-3">
                Tables
            </v-toolbar-title>
            <v-btn
                v-bind:prepend-icon="mdiPlus"
                class="me-2"
                v-on:click="begin"
            >
                New table
            </v-btn>
        </AppBarContent>
        <v-alert
            v-if="failure !== null"
            type="error"
            class="ma-4"
        >
            {{ failure }}
        </v-alert>
        <v-list
            v-if="tables.length > 0"
            lines="two"
        >
            <v-list-item
                v-for="table of tables"
                v-bind:key="table.path"
                v-bind:to="routeForMime(table.path, table.mimeType)"
                v-bind:prepend-icon="mdiTable"
                v-bind:title="table.title"
                v-bind:subtitle="table.columns"
            />
        </v-list>
        <p
            v-else-if="isListed"
            class="text-medium-emphasis pa-4"
        >
            No tables yet. One is a note that says what its columns are, and a CSV file beside it with
            the rows.
        </p>
        <v-dialog
            v-model="dialogIsOpen"
            max-width="440"
        >
            <v-card title="New table">
                <v-form v-on:submit.prevent="create">
                    <v-card-text>
                        <v-text-field
                            v-model="name"
                            label="Name"
                            hint="Its note and its CSV file are named so. A slash puts it in a folder: log/purchases."
                            persistent-hint
                            v-bind:error-messages="name === '' ? undefined : nameError"
                            autofocus
                        />
                    </v-card-text>
                    <v-card-actions>
                        <v-spacer />
                        <v-btn v-on:click="dialogIsOpen = false">
                            Cancel
                        </v-btn>
                        <v-btn
                            type="submit"
                            color="primary"
                            v-bind:disabled="nameError !== undefined"
                        >
                            Say its columns
                        </v-btn>
                    </v-card-actions>
                </v-form>
            </v-card>
        </v-dialog>
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';

import { mdiPlus, mdiTable } from '@mdi/js';

import AppBarContent from '@/components/AppBarContent.vue';
import { statusOf } from '@/api';
import { routeForMime } from '@/file-route';
import { useFilesStore } from '@/stores/files';
import { declaringNoteOf, isTableNote } from '@/tables';

const emit = defineEmits<{
    (e: 'tokenExpired', callback: () => void): void;
}>();

const router = useRouter();
const files = useFilesStore();

const failure = ref<string | null>(null);
const isListed = ref(false);
const dialogIsOpen = ref(false);
const name = ref('');

const tables = computed(() => files.entries
    .filter(isTableNote)
    .map((entry) => {
        const { fields } = Object((entry.metadata as unknown as { table: unknown }).table) as { fields?: unknown };
        return {
            path: entry.path,
            mimeType: entry.mime_type,
            title: entry.title ?? entry.path,
            columns: Object.keys(Object(fields)).join(', '),
        };
    })
    .sort((a, b) => a.title.localeCompare(b.title)));

const stem = computed(() => name.value.trim().replace(/\.(?:md|csv)$/, ''));
const nameError = computed<string | undefined>(() => {
    if (stem.value === '' || stem.value.startsWith('.') || stem.value.split('/').some((part) => part.trim() === '')) {
        return 'Give it a name.';
    }
    if (files.entries.some((entry) => entry.path === `${stem.value}.md`)) {
        return 'There is a note of this name.';
    }
    const note = declaringNoteOf(`${stem.value}.csv`, (path) => files.entries.find((entry) => entry.path === path));
    if (note !== undefined && files.entries.some((entry) => entry.path === `${stem.value}.csv`)) {
        return `${stem.value}.csv holds rows of ${note.title ?? note.path}.`;
    }
    return undefined;
});

async function load(): Promise<void> {
    failure.value = null;
    try {
        await files.list();
        isListed.value = true;
    }
    catch (error) {
        if (statusOf(error) === 401) {
            emit('tokenExpired', load);
            return;
        }
        failure.value = String(error);
    }
}

onMounted(() => {
    document.title = `Tables | ${import.meta.env.VITE_APP_NAME}`;
    void load();
});

function begin(): void {
    name.value = '';
    dialogIsOpen.value = true;
}

function create(): void {
    if (nameError.value !== undefined) {
        return;
    }
    // A CSV file there already is what its columns are worked out from.
    const csv = `${stem.value}.csv`;
    const isThere = files.entries.some((entry) => entry.path === csv);
    void router.push({
        name: 'Note',
        params: { path: `${stem.value}.md`.split('/') },
        query: { mode: 'create', table: isThere ? csv : '' },
    });
}
</script>
