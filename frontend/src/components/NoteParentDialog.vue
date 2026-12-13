<template>
    <v-dialog
        v-bind:model-value="modelValue"
        max-width="600px"
        v-on:update:model-value="$emit('update:modelValue', $event)"
        v-on:after-leave="isDrawn = false"
    >
        <v-card>
            <v-card-title>
                <span class="text-h5">Move Note</span>
            </v-card-title>
            <!-- A column, so that in a window too short for the dialog the list gives up its height
                 before the buttons go off the bottom. -->
            <v-card-text class="d-flex flex-column">
                <div class="flex-shrink-0">
                    <p>Select the note to put <strong>{{ name }}</strong> under:</p>
                    <p class="text-caption text-medium-emphasis">
                        The note keeps its file name, and the notes under it move with it.
                    </p>
                </div>
                <!-- Made anew on each opening, so that it takes the focus each time. -->
                <v-text-field
                    v-bind:key="openings"
                    v-model="search"
                    label="Search notes"
                    placeholder="Title or path"
                    autocomplete="off"
                    autofocus
                    clearable
                    hide-details
                    density="compact"
                    v-bind:prepend-inner-icon="mdiMagnify"
                    class="flex-shrink-0"
                    v-on:keydown="onSearchKeydown"
                ></v-text-field>
                <FilesSyncProgress class="mb-2 flex-shrink-0" />
                <!-- Bordered and scrolled as one with what is said below the options, which the
                     listbox holds none of. -->
                <div class="parent-box border rounded">
                    <!-- One to choose, as a screen reader says it: each row an option, and the
                         one the button moves the note under selected. -->
                    <v-list
                        role="listbox"
                        aria-label="Parent notes"
                        density="compact"
                    >
                        <!-- No note, so no search leaves it out. -->
                        <v-list-item
                            title="Top level (no parent)"
                            role="option"
                            v-bind:aria-selected="selected === null"
                            color="primary"
                            v-bind:prepend-icon="mdiFolderOutline"
                            v-bind:active="selected === null"
                            v-on:click="chosen = null"
                        >
                            <template
                                v-if="here === null"
                                v-slot:append
                            >
                                <span class="text-caption text-medium-emphasis">Current</span>
                            </template>
                        </v-list-item>
                        <!-- Drawn alone: a listbox holds nothing but options. -->
                        <v-divider aria-hidden="true"></v-divider>
                        <v-list-item
                            v-for="candidate of shown"
                            v-bind:key="candidate.path"
                            v-bind:title="candidate.title"
                            v-bind:subtitle="candidate.path"
                            role="option"
                            v-bind:aria-selected="selected === candidate.path"
                            color="primary"
                            v-bind:prepend-icon="mdiFileDocumentOutline"
                            v-bind:active="selected === candidate.path"
                            v-on:click="chosen = candidate.path"
                        >
                            <template
                                v-if="candidate.path === here"
                                v-slot:append
                            >
                                <span class="text-caption text-medium-emphasis">Current</span>
                            </template>
                        </v-list-item>
                    </v-list>
                    <!-- Outside the listbox, and there before anything is said in it, for a
                         screen reader to say it when it is. -->
                    <div role="status">
                        <div
                            v-if="matched.length === 0"
                            class="text-medium-emphasis px-4 pb-2"
                        >{{ isListing && candidates.length === 0 ? 'Listing the notes…' : 'No notes match.' }}</div>
                        <div
                            v-else-if="matched.length > shown.length"
                            class="text-caption text-medium-emphasis px-4 pb-2"
                        >{{ (matched.length - shown.length).toLocaleString() }} more: search to find one.</div>
                    </div>
                </div>
                <div
                    v-if="(listingError ?? refusal) !== null"
                    role="alert"
                    class="text-caption text-error mt-2 flex-shrink-0"
                >{{ listingError ?? refusal }}</div>
            </v-card-text>
            <v-card-actions>
                <!-- A search may leave the note chosen out of the list, and the button acts on it
                     all the same. -->
                <span
                    v-bind:id="chosenId"
                    class="chosen-parent text-body-2 text-truncate"
                    v-bind:title="chosenPlace"
                ><span class="text-medium-emphasis">Under:</span> {{ chosenName }}</span>
                <v-btn
                    variant="text"
                    v-on:click="$emit('update:modelValue', false)"
                >Cancel</v-btn>
                <!-- Described by the label, or a screen reader would say only what the button does,
                     not where. -->
                <v-btn
                    color="primary"
                    v-bind:disabled="!canMove"
                    v-bind:aria-describedby="chosenId"
                    v-on:click="confirm"
                >Move Here</v-btn>
            </v-card-actions>
        </v-card>
    </v-dialog>
</template>

<script lang="ts" setup>
// Where a note goes in the note tree: under another note, or at the top level.
//
// A list to search rather than the tree itself, which the task picker draws: most notes are at
// the top level, some 1,600 of them, so a tree of them all is a list that long before anything is
// typed, and the note looked for is found by its title either way.

import { computed, nextTick, ref, useId, watch } from 'vue';

import { mdiFileDocumentOutline, mdiFolderOutline, mdiMagnify } from '@mdi/js';
import axios from 'axios';

import { moveNote, refusalOf } from '@/api';
import type { ListEntry2 } from '@/api';
import FilesSyncProgress from '@/components/FilesSyncProgress.vue';
import { canHaveChildNote, parentNoteOf } from '@/note-forest';
import { stripExtension } from '@/path-forest';
import { useAppStore } from '@/stores/app';
import { useFilesStore } from '@/stores/files';

interface Candidate {
    path: string;
    title: string;
    // What a search is matched against: the title and the path, in lower case.
    text: string;
}

// As many as a search for a word or two leaves, without a row for each note on every key.
const SHOWN = 50;

const props = defineProps<{
    modelValue: boolean;
    // The note being moved.
    path: string;
    title: string;
}>();

const emit = defineEmits<{
    (e: 'update:modelValue', value: boolean): void;
    // The note to move it under, `null` for the top level.
    (e: 'move', parent: string | null): void;
}>();

const appStore = useAppStore();
const files = useFilesStore();

// By its file name where its heading is empty, as the rows name such a note.
const name = computed<string>(() => props.title || props.path.slice(props.path.lastIndexOf('/') + 1));

// The parent the reader has chosen: `null` for the top level, and `undefined` until they choose
// one, for the dialog to stand on where the note is. That follows the listing, which may come only
// after the dialog has opened, as it does just after a page loads: copied as the dialog opened, it
// would have put every note at the top level, and kept it there with the button enabled.
const chosen = ref<string | null | undefined>(undefined);
const search = ref<string | null>('');
// How many times the dialog has opened.
const openings = ref(0);
// The label's, which describes the button.
const chosenId = useId();
// Whether the dialog is drawn: from its opening until it has finished scaling out, which it does
// with the rows it had rather than with none.
const isDrawn = ref(false);
// Whether the listing synced as the dialog opened is still to come, and why it did not.
const isListing = ref(false);
const listingError = ref<string | null>(null);

// Where the note is, as a row of the list stands for it: the note it is under, `null` for the top
// level, and `undefined` for a directory no note covers, which the tree draws it under and no row
// stands for. Choosing the top level moves it out of there.
const here = computed<string | null | undefined>(() => {
    const parent = parentNoteOf(files.entries, props.path);
    return parent === null && props.path.includes('/') ? undefined : parent;
});

// The row the dialog stands on, and where Move Here puts the note.
const selected = computed<string | null | undefined>(() => (chosen.value === undefined ? here.value : chosen.value));

// The notes the note can go under, the latest changed first: not itself, nor a note under it.
const candidates = computed<Candidate[]>(() => {
    // Nothing while the dialog is not drawn, which would otherwise be worked out on every sync.
    if (!isDrawn.value) {
        return [];
    }
    const own = `${stripExtension(props.path)}/`;
    // Read once, as each time is below, rather than at every comparison the sort makes: over 2,900
    // notes that held the dialog's opening for some 100 ms more at a sixth of a desktop's speed.
    const parent = here.value;
    return files.entries
        .filter((entry: ListEntry2) => entry.mime_type === 'text/markdown'
            && canHaveChildNote(entry.path)
            && entry.path !== props.path
            && !entry.path.startsWith(own))
        .map((entry) => ({ entry, time: Date.parse(entry.time) }))
        // The note it is under now comes first, so the dialog opens with it in sight. A time that
        // does not read goes last, as `compareInstantsDesc` puts it.
        .sort((a, b) => Number(b.entry.path === parent) - Number(a.entry.path === parent)
            || Number(Number.isNaN(a.time)) - Number(Number.isNaN(b.time))
            || (Number.isNaN(a.time) ? 0 : b.time - a.time)
            || a.entry.path.localeCompare(b.entry.path))
        .map(({ entry }) => {
            // By its file name where its heading is empty, as `# ` alone leaves it, or the row would
            // have no title and the label would name nothing.
            const title = entry.title || entry.path.slice(entry.path.lastIndexOf('/') + 1);
            return { path: entry.path, title, text: `${title}\n${entry.path}`.toLowerCase() };
        });
});

const matched = computed<Candidate[]>(() => {
    const terms = (search.value ?? '').toLowerCase().split(/\s+/).filter((term) => term !== '');
    return candidates.value.filter((candidate) => terms.every((term) => candidate.text.includes(term)));
});

const shown = computed<Candidate[]>(() => matched.value.slice(0, SHOWN));

// The directory the note is in, for one no note covers.
const directory = computed<string>(() => props.path.slice(0, Math.max(props.path.lastIndexOf('/'), 0)));

const chosenName = computed<string>(() => {
    if (selected.value === undefined) {
        // As the tree names the directory.
        return directory.value.slice(directory.value.lastIndexOf('/') + 1);
    }
    if (selected.value === null) {
        return 'Top level';
    }
    return candidates.value.find((candidate) => candidate.path === selected.value)?.title ?? selected.value;
});

// Where it is, as notes in different places may share a title.
const chosenPlace = computed<string>(() => {
    if (selected.value === undefined) {
        return `${directory.value}/`;
    }
    return selected.value ?? 'Top level';
});

// What moried says of a move under the parent chosen, asked as it is chosen: whether it would
// move anything, and why not where it would be refused. moried lays a move out, for the MCP tool
// as for this dialog, so it is asked rather than worked out here a second way; nothing is moved
// until the button is pressed. `null` until the answer for the parent chosen has come.
const tried = ref<{ parent: string | null; moves: boolean; refusal: string | null } | null>(null);

const answer = computed(() => (
    tried.value !== null && tried.value.parent === selected.value ? tried.value : null
));

const refusal = computed<string | null>(() => answer.value?.refusal ?? null);

// Not where the note already is, which the dialog opens on, nor before the listing synced as the
// dialog opened has come, which is what says where that is.
const canMove = computed<boolean>(() => !isListing.value && listingError.value === null && answer.value?.moves === true);

function tryMove(parent: string | null | undefined): void {
    tried.value = null;
    // The reader's own choice only: where the note is needs no asking.
    if (!props.modelValue || parent === undefined || chosen.value === undefined) {
        return;
    }
    const path = props.path;
    // Only the answer for the parent still chosen counts.
    const current = (): boolean => props.modelValue && props.path === path && selected.value === parent;
    moveNote(path, parent, true).then((renames) => {
        if (current()) {
            tried.value = { parent, moves: renames.length > 0, refusal: null };
        }
    }).catch((error) => {
        if (!current()) {
            return;
        }
        if (axios.isAxiosError(error) && error.response?.status === 401) {
            appStore.invalidateToken(() => tryMove(parent));
            return;
        }
        const reason = refusalOf(error)
            ?? (axios.isAxiosError(error) && error.response?.status === 404
                ? 'The note is no longer there.'
                : `Could not ask about the move: ${error instanceof Error ? error.message : String(error)}`);
        tried.value = { parent, moves: false, refusal: reason };
    });
}

watch(selected, tryMove);

// Once, while the dialog is open: Enter pressed again on the button as it closes would start the
// same move over, which moried refuses once the first has moved the files.
function confirm(): void {
    if (props.modelValue && canMove.value && selected.value !== undefined) {
        emit('move', selected.value);
        emit('update:modelValue', false);
    }
}

// Escape gives up a word an input method composes, and is kept from Vuetify, which would close the
// dialog with it, and the search with it.
function onSearchKeydown(event: KeyboardEvent): void {
    if (event.isComposing && event.key === 'Escape') {
        event.stopPropagation();
    }
}

// As the search palette is synced as it opens, so a note added under this one elsewhere goes with
// it. A sync that finds nothing changed keeps the listing, so the list has nothing to work out
// again. Only the latest opening's answer counts.
function listFiles(opening: number): void {
    isListing.value = true;
    listingError.value = null;
    files.refresh().then(() => {
        if (opening === openings.value) {
            isListing.value = false;
        }
    }).catch((error) => {
        if (opening !== openings.value) {
            return;
        }
        if (axios.isAxiosError(error) && error.response?.status === 401) {
            appStore.invalidateToken(() => listFiles(opening));
            return;
        }
        isListing.value = false;
        listingError.value = `Could not list the notes: ${error instanceof Error ? error.message : String(error)}`;
    });
}

// A parent chosen that leaves the listing while the dialog is open, as a sync may take one, gives
// way to where the note is, so the label and the button say what choosing does. Not to the top
// level, as the task picker gives way to the root: that would move the note where the reader never
// chose, at the press of a button they had seen enabled.
watch(candidates, (now) => {
    if (typeof chosen.value === 'string' && !now.some((candidate) => candidate.path === chosen.value)) {
        chosen.value = undefined;
    }
});

// Where the focus was as the dialog opened, to give back as it closes, as Vuetify gives it back to
// an activator: the view opens this one from a button or a menu without making either one, and
// the focus would otherwise go to the page, from where Tab starts again at its top.
let returnFocusTo: HTMLElement | null = null;

// Start from where the note is now.
watch(() => props.modelValue, async (isOpen) => {
    if (isOpen) {
        returnFocusTo = document.activeElement instanceof HTMLElement && document.activeElement !== document.body
            ? document.activeElement
            : null;
        isDrawn.value = true;
        chosen.value = undefined;
        // Asked anew: the answer the last opening had was for the files as they were then.
        tried.value = null;
        search.value = '';
        openings.value += 1;
        listFiles(openings.value);
        return;
    }
    // Once the dialog has let the focus go. Not to a menu item, which has gone with its menu.
    await nextTick();
    if (returnFocusTo?.isConnected) {
        returnFocusTo.focus({ preventScroll: true });
    }
    returnFocusTo = null;
});
</script>

<style scoped>
/* Scrolls, rather than push the buttons off a window too short even for the list's least height. */
.v-card-text {
    min-height: 0;
    overflow-y: auto;
}

/* Of one height, however few rows a search leaves, or the dialog, centred, would move the field
   being typed into. Less in a window too short for it, down to a few rows. */
.parent-box {
    flex: 0 1 400px;
    min-height: 120px;
    overflow-y: auto;
}

/* Taking the room the buttons leave, and cut short rather than push them out of the dialog. */
.chosen-parent {
    flex: 1 1 0;
    padding-inline: 8px;
}
</style>
