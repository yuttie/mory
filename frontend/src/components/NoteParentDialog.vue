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
                    <p>Select where to put <strong>{{ name }}</strong>: under a note, or in a folder.</p>
                    <p class="text-caption text-medium-emphasis">
                        The note keeps its file name, and the notes under it move with it.
                    </p>
                </div>
                <!-- Made anew on each opening, so that it takes the focus each time. -->
                <v-text-field
                    v-bind:key="openings"
                    v-model="search"
                    label="Search notes and folders"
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
                         one the button moves the note to selected. -->
                    <v-list
                        role="listbox"
                        aria-label="Places"
                        density="compact"
                    >
                        <!-- No note, so no search leaves it out. -->
                        <v-list-item
                            title="Top level (no parent)"
                            role="option"
                            v-bind:aria-selected="selected === ''"
                            color="primary"
                            v-bind:prepend-icon="mdiFolderHomeOutline"
                            v-bind:active="selected === ''"
                            v-on:click="chosen = ''"
                        >
                            <template
                                v-if="here === ''"
                                v-slot:append
                            >
                                <span class="text-caption text-medium-emphasis">Current</span>
                            </template>
                        </v-list-item>
                        <!-- Drawn alone: a listbox holds nothing but options. -->
                        <v-divider aria-hidden="true"></v-divider>
                        <v-list-item
                            v-for="candidate of shown"
                            v-bind:key="candidate.subtitle"
                            v-bind:title="candidate.title"
                            v-bind:subtitle="candidate.subtitle"
                            role="option"
                            v-bind:aria-selected="selected === candidate.directory"
                            color="primary"
                            v-bind:prepend-icon="candidate.note === undefined ? mdiFolderOutline : mdiFileDocumentOutline"
                            v-bind:active="selected === candidate.directory"
                            v-on:click="chosen = candidate.directory"
                        >
                            <template
                                v-if="candidate.directory === here"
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
                        >{{ isListing && candidates.length === 0 ? 'Listing the notes…' : 'Nothing matches.' }}</div>
                        <div
                            v-else-if="matched.length > shown.length"
                            class="text-caption text-medium-emphasis px-4 pb-2"
                        >{{ (matched.length - shown.length).toLocaleString() }} more: search to find one.</div>
                    </div>
                </div>
                <!-- Made in the place chosen, which a folder is as the move puts the note in it: Git
                     keeps no empty directory. -->
                <v-text-field
                    v-model="newFolder"
                    label="New folder (optional)"
                    placeholder="Made in the place chosen"
                    autocomplete="off"
                    clearable
                    hide-details
                    density="compact"
                    v-bind:prepend-inner-icon="mdiFolderPlusOutline"
                    class="flex-shrink-0 mt-2"
                    v-on:keydown="onNewFolderKeydown"
                />
                <div
                    v-if="(listingError ?? refusal) !== null"
                    role="alert"
                    class="text-caption text-error mt-2 flex-shrink-0"
                >{{ listingError ?? refusal }}</div>
            </v-card-text>
            <v-card-actions>
                <!-- A search may leave the place chosen out of the list, and the button acts on it
                     all the same. -->
                <span
                    v-bind:id="chosenId"
                    class="chosen-parent text-body-2 text-truncate"
                    v-bind:title="chosenPlace"
                ><span class="text-medium-emphasis">{{ chosenLabel.how }}</span> {{ chosenLabel.name }}</span>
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
// Where a note goes in the note tree: under another note, in a folder, or at the top level. Each is
// a directory, which is what moried is asked to move the note into: the one a note covers, a
// folder's own, a new one made in either, or the top level's.
//
// A list to search rather than the tree itself, which the task picker draws: most notes are at
// the top level, some 1,600 of them, so a tree of them all is a list that long before anything is
// typed, and the note looked for is found by its title either way.

import { computed, nextTick, ref, useId, watch } from 'vue';

import { mdiFileDocumentOutline, mdiFolderHomeOutline, mdiFolderOutline, mdiFolderPlusOutline, mdiMagnify } from '@mdi/js';
import axios from 'axios';

import { moveNote, refusalOf } from '@/api';
import type { ListEntry2 } from '@/api';
import FilesSyncProgress from '@/components/FilesSyncProgress.vue';
import { canHaveChildNote, isHiddenPath } from '@/note-forest';
import { stripExtension } from '@/path-forest';
import { useAppStore } from '@/stores/app';
import { useFilesStore } from '@/stores/files';

// A place to move the note to, which a row stands for: a note, to go under, or a folder no note
// covers, to go into.
interface Candidate {
    // The directory the note goes in: the one the note covers, or the folder's own.
    directory: string;
    // The note's path, for a note's row.
    note?: string;
    title: string;
    // The note's path, or the folder's with a slash: what the row says under its title.
    subtitle: string;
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
    // The directory to move it into: the one a note covers, a folder's, or `''` for the top level.
    (e: 'move', folder: string): void;
}>();

const appStore = useAppStore();
const files = useFilesStore();

// By its file name where its heading is empty, as the rows name such a note.
const name = computed<string>(() => props.title || props.path.slice(props.path.lastIndexOf('/') + 1));

// The place the reader has chosen, as the directory it puts the note in, `''` for the top level, and
// `undefined` until they choose one, for the dialog to stand on where the note is.
const chosen = ref<string | undefined>(undefined);
const search = ref<string | null>('');
// A folder to make in the place chosen, and put the note in.
const newFolder = ref<string | null>('');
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

// The directory the note is in, `''` at the top level: where it is, which a row stands for once the
// listing has come, whether a note covers it or not.
const here = computed<string>(() => props.path.slice(0, Math.max(props.path.lastIndexOf('/'), 0)));

// The row the dialog stands on.
const selected = computed<string>(() => chosen.value ?? here.value);

// The folder typed, without a slash at either end, as it is made in the place chosen.
const typedFolder = computed<string>(() => (newFolder.value ?? '').trim().replace(/^\/+|\/+$/g, ''));

// Where Move Here puts the note: the place chosen, or the folder typed made in it.
const destination = computed<string>(() => {
    if (typedFolder.value === '') {
        return selected.value;
    }
    return selected.value === '' ? typedFolder.value : `${selected.value}/${typedFolder.value}`;
});

// The places the note can go, the latest changed first: notes to go under, and the folders no note
// covers. Not the note itself, nor a note or a folder under it, nor the application's directories.
const candidates = computed<Candidate[]>(() => {
    // Nothing while the dialog is not drawn, which would otherwise be worked out on every sync.
    if (!isDrawn.value) {
        return [];
    }
    const own = stripExtension(props.path);
    const isOwn = (directory: string): boolean => directory === own || directory.startsWith(`${own}/`);
    // Read once, as each time is below, rather than at every comparison the sort makes: over 2,900
    // notes that held the dialog's opening for some 100 ms more at a sixth of a desktop's speed.
    const parent = here.value;
    const notes = files.entries
        .filter((entry: ListEntry2) => entry.mime_type === 'text/markdown'
            && canHaveChildNote(entry.path)
            && entry.path !== props.path
            && !entry.path.startsWith(`${own}/`))
        .map((entry): Candidate & { time: number } => {
            // By its file name where its heading is empty, as `# ` alone leaves it, or the row would
            // have no title and the label would name nothing.
            const title = entry.title || entry.path.slice(entry.path.lastIndexOf('/') + 1);
            return {
                directory: stripExtension(entry.path),
                note: entry.path,
                title,
                subtitle: entry.path,
                text: `${title}\n${entry.path}`.toLowerCase(),
                time: Date.parse(entry.time),
            };
        });
    // Each folder with the newest time of what is in it, as the tree dates one.
    const covered = new Set(files.entries
        .filter((entry: ListEntry2) => entry.mime_type === 'text/markdown' && canHaveChildNote(entry.path))
        .map((entry) => stripExtension(entry.path)));
    const folders = new Map<string, number>();
    for (const entry of files.entries) {
        if (isHiddenPath(entry.path)) {
            continue;
        }
        const time = Date.parse(entry.time);
        for (let cut = entry.path.lastIndexOf('/'); cut > 0; cut = entry.path.lastIndexOf('/', cut - 1)) {
            const directory = entry.path.slice(0, cut);
            const newest = folders.get(directory);
            folders.set(directory, newest === undefined || Number.isNaN(newest) || time > newest ? time : newest);
        }
    }
    const loose = [...folders]
        .filter(([directory]) => !covered.has(directory) && !isOwn(directory))
        .map(([directory, time]): Candidate & { time: number } => {
            const title = directory.slice(directory.lastIndexOf('/') + 1);
            return { directory, title, subtitle: `${directory}/`, text: `${title}\n${directory}/`.toLowerCase(), time };
        });
    return [...notes, ...loose]
        // The place it is in now comes first, so the dialog opens with it in sight. A time that
        // does not read goes last, as `compareInstantsDesc` puts it.
        .sort((a, b) => Number(b.directory === parent) - Number(a.directory === parent)
            || Number(Number.isNaN(a.time)) - Number(Number.isNaN(b.time))
            || (Number.isNaN(a.time) ? 0 : b.time - a.time)
            || a.subtitle.localeCompare(b.subtitle))
        .map(({ time: _, ...candidate }) => candidate);
});

const matched = computed<Candidate[]>(() => {
    const terms = (search.value ?? '').toLowerCase().split(/\s+/).filter((term) => term !== '');
    return candidates.value.filter((candidate) => terms.every((term) => candidate.text.includes(term)));
});

const shown = computed<Candidate[]>(() => matched.value.slice(0, SHOWN));

// The note the place chosen is under, where a note's row stands for it.
const chosenNote = computed<Candidate | undefined>(() => (
    typedFolder.value === '' ? candidates.value.find((candidate) => candidate.directory === selected.value && candidate.note !== undefined) : undefined
));

// How the label beside the button says where the note goes: under a note by its title, in a folder
// by its name, as the tree names one, and a folder typed as new where nothing is in it yet.
const chosenLabel = computed<{ how: string; name: string }>(() => {
    if (destination.value === '') {
        return { how: 'Under:', name: 'Top level' };
    }
    if (chosenNote.value !== undefined) {
        return { how: 'Under:', name: chosenNote.value.title };
    }
    const name = destination.value.slice(destination.value.lastIndexOf('/') + 1);
    const prefix = `${destination.value}/`;
    const isNew = typedFolder.value !== '' && !files.entries.some((entry: ListEntry2) => entry.path.startsWith(prefix));
    return { how: 'In:', name: isNew ? `${name} (new)` : name };
});

// Where it is, as notes in different places may share a title.
const chosenPlace = computed<string>(() => {
    if (destination.value === '') {
        return 'Top level';
    }
    return chosenNote.value?.note ?? `${destination.value}/`;
});

// What moried says of a move to the place chosen, asked as it is chosen: whether it would move
// anything, and why not where it would be refused. moried lays a move out, for the MCP tool as for
// this dialog, so it is asked rather than worked out here a second way; nothing is moved until the
// button is pressed. `null` until the answer for the place chosen has come.
const tried = ref<{ folder: string; moves: boolean; refusal: string | null } | null>(null);

const answer = computed(() => (
    tried.value !== null && tried.value.folder === destination.value ? tried.value : null
));

const refusal = computed<string | null>(() => answer.value?.refusal ?? null);

// Not where the note already is, which the dialog opens on, nor before the listing synced as the
// dialog opened has come, which is what says where that is.
const canMove = computed<boolean>(() => !isListing.value && listingError.value === null && answer.value?.moves === true);

function tryMove(folder: string): void {
    tried.value = null;
    // Where the note is needs no asking.
    if (!props.modelValue || folder === here.value) {
        return;
    }
    const path = props.path;
    // Only the answer for the place still chosen counts.
    const current = (): boolean => props.modelValue && props.path === path && destination.value === folder;
    moveNote(path, folder, true).then((renames) => {
        if (current()) {
            tried.value = { folder, moves: renames.length > 0, refusal: null };
        }
    }).catch((error) => {
        if (!current()) {
            return;
        }
        if (axios.isAxiosError(error) && error.response?.status === 401) {
            appStore.invalidateToken(() => tryMove(folder));
            return;
        }
        const reason = refusalOf(error)
            ?? (axios.isAxiosError(error) && error.response?.status === 404
                ? 'The note is no longer there.'
                : `Could not ask about the move: ${error instanceof Error ? error.message : String(error)}`);
        tried.value = { folder, moves: false, refusal: reason };
    });
}

watch(destination, tryMove);

// Once, while the dialog is open: Enter pressed again on the button as it closes would start the
// same move over, which moried refuses once the first has moved the files.
function confirm(): void {
    if (props.modelValue && canMove.value) {
        emit('move', destination.value);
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

// As the search's, and Enter moves the note there once moried has said it can, as the button does.
function onNewFolderKeydown(event: KeyboardEvent): void {
    onSearchKeydown(event);
    if (event.key === 'Enter' && !event.isComposing) {
        confirm();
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

// A place chosen that leaves the listing while the dialog is open, as a sync may take one, gives
// way to where the note is, so the label and the button say what choosing does. Not to the top
// level, as the task picker gives way to the root: that would move the note where the reader never
// chose, at the press of a button they had seen enabled.
watch(candidates, (now) => {
    if (chosen.value !== undefined && chosen.value !== '' && !now.some((candidate) => candidate.directory === chosen.value)) {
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
        newFolder.value = '';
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
