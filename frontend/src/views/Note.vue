<template>
    <div id="note">
        <template v-if="notFound">
            <div>
                <h1>Not Found</h1>
            </div>
        </template>
        <template v-else>
            <AppBarContent>
                <v-toolbar-title v-bind:class="{ 'ms-2': $vuetify.display.smAndDown, 'ms-3': !$vuetify.display.smAndDown }">
                    <nav
                        ref="breadcrumbScroller"
                        class="note-breadcrumbs"
                        v-bind:class="{ 'clipped-left': breadcrumbsClippedLeft, 'clipped-right': breadcrumbsClippedRight }"
                        aria-label="Note breadcrumbs"
                        v-on:scroll.passive="updateBreadcrumbOverflow"
                    >
                        <ol class="note-breadcrumb-list">
                            <li
                                v-for="(crumb, index) in breadcrumbs"
                                v-bind:key="index"
                                v-bind:aria-current="index === breadcrumbs.length - 1 ? 'page' : undefined"
                            >
                                <span
                                    v-if="index > 0"
                                    class="divider"
                                    aria-hidden="true"
                                >
                                    /
                                </span>
                                <router-link
                                    v-if="crumb.to"
                                    v-bind:to="crumb.to"
                                    v-bind:title="crumb.title"
                                >
                                    {{ crumb.title }}
                                </router-link>
                                <span
                                    v-else
                                    v-bind:title="crumb.title"
                                >
                                    {{ crumb.title }}
                                </span>
                            </li>
                        </ol>
                    </nav>
                </v-toolbar-title>
                <!-- Three panes side by side need room the title also wants. Below `md` the bar
                     gets one button instead, showing the pane the tap would bring up; the pair it
                     swaps between are the two a narrow screen is wide enough for. -->
                <v-icon-btn
                    v-if="$vuetify.display.smAndDown"
                    v-bind:icon="editorIsVisible ? mdiFileDocument : mdiPencil"
                    v-bind:title="editorIsVisible ? 'Viewer' : 'Editor'"
                    class="mr-1"
                    v-on:click="setMode(editorIsVisible ? 0 : 2)"
                ></v-icon-btn>
                <v-btn-toggle
                    v-else
                    v-bind:model-value="selectedMode"
                    mandatory
                    class="mr-1"
                    border
                    v-on:update:model-value="setMode"
                >
                    <v-btn class="px-5" v-bind:value="0" icon title="Viewer"           ><v-icon>{{ mdiFileDocument     }}</v-icon></v-btn>
                    <v-btn class="px-5" v-bind:value="1" icon title="Editor and viewer"><v-icon>{{ mdiFileDocumentEdit }}</v-icon></v-btn>
                    <v-btn class="px-5" v-bind:value="2" icon title="Editor"           ><v-icon>{{ mdiPencil           }}</v-icon></v-btn>
                </v-btn-toggle>
                <!-- The mode, Save and the sidebar are what writing a note needs, so they keep
                     their place in the bar at every width; the rest wait in a menu until the bar
                     is wide enough to spell them out. -->
                <v-icon-btn
                    v-bind:icon="mdiContentSave"
                    title="Save"
                    v-bind:color="needSave ? 'pink' : undefined"
                    v-bind:disabled="!needSave"
                    v-on:click.stop="saveIfNeeded"
                ></v-icon-btn>
                <v-icon-btn
                    v-bind:icon="mdiPageLayoutSidebarRight"
                    v-bind:title="sidebarIsVisible ? 'Hide metadata and contents' : 'Show metadata and contents'"
                    v-bind:active="sidebarIsVisible ? true : undefined"
                    v-on:click="sidebarIsVisible = !sidebarIsVisible"
                ></v-icon-btn>
                <template v-if="$vuetify.display.mdAndUp">
                    <v-icon-btn v-bind:icon="lockScroll ? mdiLock : mdiLockOpen" v-bind:title="lockScroll ? 'Unlock scroll' : 'Lock scroll'" v-bind:active="lockScroll ? true : undefined" v-on:click="lockScroll = !lockScroll"></v-icon-btn>
                    <v-icon-btn v-bind:icon="mdiCompareVertical" title="Compare with upstream" v-on:click="notifyUpstreamState"></v-icon-btn>
                    <v-icon-btn v-bind:icon="mdiReload" title="Reload" v-bind:disabled="needSave" v-on:click="reload"></v-icon-btn>
                    <v-icon-btn
                        v-bind:icon="mdiRenameBox"
                        title="Rename"
                        v-bind:disabled="!canRename"
                        v-on:click="renameDialogIsVisible = true"
                    ></v-icon-btn>
                    <v-icon-btn
                        v-bind:icon="mdiFileMove"
                        title="Move"
                        class="mr-2"
                        v-bind:disabled="!canMove"
                        v-on:click="moveDialogIsVisible = true"
                    ></v-icon-btn>
                </template>
                <v-menu v-else location="bottom end">
                    <template v-slot:activator="{ props: menuProps }">
                        <v-icon-btn
                            v-bind="menuProps"
                            v-bind:icon="mdiDotsVertical"
                            title="More"
                            class="mr-2"
                        ></v-icon-btn>
                    </template>
                    <v-list>
                        <v-list-item
                            v-bind:title="lockScroll ? 'Unlock scroll' : 'Lock scroll'"
                            v-bind:prepend-icon="lockScroll ? mdiLock : mdiLockOpen"
                            v-on:click="lockScroll = !lockScroll"
                        ></v-list-item>
                        <v-list-item
                            title="Compare with upstream"
                            v-bind:prepend-icon="mdiCompareVertical"
                            v-on:click="notifyUpstreamState"
                        ></v-list-item>
                        <v-list-item
                            title="Reload"
                            v-bind:prepend-icon="mdiReload"
                            v-bind:disabled="needSave"
                            v-on:click="reload"
                        ></v-list-item>
                        <v-list-item
                            title="Rename"
                            v-bind:prepend-icon="mdiRenameBox"
                            v-bind:disabled="!canRename"
                            v-on:click="renameDialogIsVisible = true"
                        ></v-list-item>
                        <v-list-item
                            title="Move"
                            v-bind:prepend-icon="mdiFileMove"
                            v-bind:disabled="!canMove"
                            v-on:click="moveDialogIsVisible = true"
                        ></v-list-item>
                    </v-list>
                </v-menu>
            </AppBarContent>
            <!-- A dialog rather than the menu this used to hang off the Rename button: the form
                 is wider than a phone, and below `md` there is no button for it to hang off,
                 since the overflow menu opens it instead. Both controls set the flag rather than
                 standing as its activator, because a dialog with one animates open from it, and
                 the field cannot take focus while that animation still hides the content. -->
            <v-dialog
                v-model="renameDialogIsVisible"
                max-width="30em"
            >
                <v-card>
                    <v-card-text>
                        <v-text-field
                            ref="newNameField"
                            label="New name"
                            v-model="newName"
                            v-bind:error-messages="newNameMessages"
                            hint="It stays in its folder, and what is under it stays under it: Move puts it elsewhere."
                            persistent-hint
                            v-on:focus="selectStem($event.target)"
                            v-on:keydown="onNewNameKeydown"
                            v-on:update:model-value="onNewNameInput"
                        ></v-text-field>
                    </v-card-text>
                    <v-card-actions>
                        <v-spacer></v-spacer>
                        <v-btn
                            variant="text"
                            v-on:click="renameDialogIsVisible = false;"
                        >Cancel</v-btn>
                        <v-btn
                            variant="text"
                            color="primary"
                            v-on:click="rename(); renameDialogIsVisible = false;"
                            v-bind:disabled="!canRenameTo"
                        >Rename</v-btn>
                    </v-card-actions>
                </v-card>
            </v-dialog>
            <NoteParentDialog
                v-model="moveDialogIsVisible"
                v-bind:path="notePath"
                v-bind:title="title"
                v-on:move="move"
            />
            <v-dialog
                v-model="showConfirmationDialog"
                max-width="25em"
            >
                <v-card>
                    <template v-if="upstreamState === 'different'">
                        <v-card-title class="text-h5">
                            Really overwrite note?
                        </v-card-title>
                        <v-card-text>
                            Upstream has been modified since the note was loaded.
                            Those changes will be lost if you continue to save the note.
                        </v-card-text>
                    </template>
                    <template v-else-if="upstreamState === 'deleted'">
                        <v-card-title class="text-h5">
                            Really create a new note?
                        </v-card-title>
                        <v-card-text>
                            Upstream has been deleted.
                            A new note will be created if you continue to save the note.
                        </v-card-text>
                    </template>
                    <template v-else>
                        <v-card-title class="text-h5">
                            Something is wrong.
                        </v-card-title>
                        <v-card-text>
                            This message should not be shown to you...
                        </v-card-text>
                    </template>
                    <v-card-actions>
                        <v-spacer></v-spacer>
                        <v-btn
                            variant="text"
                            v-on:click="showConfirmationDialog = false;"
                        >
                            Cancel
                        </v-btn>

                        <v-btn
                            color="error"
                            variant="text"
                            v-on:click="confirmSave"
                        >
                            OK
                        </v-btn>
                    </v-card-actions>
                </v-card>
            </v-dialog>
            <EditableViewer
                v-model="text"
                v-bind:text-id="textId"
                v-bind:being-replaced="isLoading"
                v-bind:path="notePath"
                v-bind:language="editorMode"
                v-bind:editor-visible="editorIsVisible"
                v-bind:viewer-visible="viewerIsVisible"
                v-bind:lock-scroll="lockScroll"
                v-bind:frontmatter="frontmatter"
                v-bind:renders="!isCsv || !showsTable"
                v-on:rendered="onRendered"
                v-on:viewer-scroll="highlightVisibleTOCItems"
                v-on:cursor="cursor = $event"
                ref="editableViewer"
            >
                <template
                    v-if="showsTable"
                    #after
                >
                    <TableView
                        v-if="isTableKnown"
                        ref="tableView"
                        v-bind:path="declaringNote ?? notePath"
                        v-bind:sought="soughtRow"
                        v-on:answered="takeFromAddress('key', 'row', 'name')"
                    />
                </template>
            </EditableViewer>
            <!-- Ordered after the app bar, so the bar spans the whole width above it: layout
                 items of equal order are stacked by their place in the component tree, and
                 this one is inside `v-main`, ahead of the bar. -->
            <!-- Below `md` the drawer is wide enough to leave the note a column too narrow to
                 read, so there it slides over the note rather than squeezing it. Two-way, because
                 a temporary drawer closes itself on the scrim or Escape, and the button that
                 opened it would otherwise go on claiming it is open. -->
            <v-navigation-drawer
                v-model="sidebarIsVisible"
                location="end"
                v-bind:permanent="$vuetify.display.mdAndUp"
                v-bind:temporary="$vuetify.display.smAndDown"
                v-bind:width="syntaxIsOpen ? 340 : 256"
                order="1"
                class="sidebar"
            >
                <div class="sidebar-contents">
                    <v-expansion-panels
                        variant="accordion"
                        multiple
                        elevation="0"
                        tile
                        v-model="sidebarPanelState"
                    >
                        <v-expansion-panel
                            class="metadata"
                            value="metadata"
                            v-if="rendered.metadata || problems.length > 0"
                        >
                            <v-expansion-panel-title>
                                <span>
                                    Metadata
                                    <v-tooltip
                                        v-if="problemsText !== null"
                                        location="bottom"
                                        v-bind:color="problemsColor"
                                    >
                                        <template v-slot:activator="{ props: tooltipProps }">
                                            <v-icon
                                                v-bind="tooltipProps"
                                                v-bind:color="problemsColor"
                                            >
                                                {{ problemsColor === 'success' ? mdiCheck : mdiAlert }}
                                            </v-icon>
                                        </template>
                                        <span>{{ problemsText }}</span>
                                    </v-tooltip>
                                </span>
                            </v-expansion-panel-title>
                            <v-expansion-panel-text>
                                <!-- As the editor says each where it marks it, for a note open in the viewer alone. -->
                                <ul
                                    v-if="problems.length > 0"
                                    class="problems"
                                >
                                    <li
                                        v-for="problem of problems"
                                        v-bind:key="`${problem.from}-${problem.to}-${problem.message}`"
                                    >
                                        <span
                                            v-bind:class="problem.severity"
                                        >Line {{ problem.line }}:</span>
                                        {{ problem.message }}
                                    </li>
                                </ul>
                                <span
                                    v-if="unreadYaml !== null"
                                    class="text-error font-weight-bold"
                                >{{ unreadYaml }}</span>
                                <pre
                                    v-if="metadataText !== null"
                                    class="metadata-content"
                                >{{ metadataText }}</pre>
                            </v-expansion-panel-text>
                        </v-expansion-panel>
                        <v-expansion-panel
                            v-if="takesFrontmatter(notePath)"
                            value="syntax"
                        >
                            <v-expansion-panel-title>
                                Frontmatter syntax
                            </v-expansion-panel-title>
                            <v-expansion-panel-text>
                                <FrontmatterSyntax
                                    v-bind:active="sidebarIsVisible && syntaxIsOpen"
                                    v-bind:text="text"
                                    v-bind:cursor="editorIsVisible ? cursor : null"
                                    v-bind:frontmatter="frontmatter"
                                    v-on:insert="insertExample"
                                />
                            </v-expansion-panel-text>
                        </v-expansion-panel>
                        <v-expansion-panel
                            class="toc"
                            value="toc"
                        >
                            <v-expansion-panel-title>
                                Table of Contents
                            </v-expansion-panel-title>
                            <v-expansion-panel-text>
                                <ol class="tree" ref="tocEl">
                                    <li v-for="h1 of toc" v-bind:key="h1.href" class="level1">
                                        <a v-bind:href="h1.href" v-on:click="jumpTo(h1.href)">{{ h1.title }}</a>
                                        <ol>
                                            <li v-for="h2 of h1.children" v-bind:key="h2.href" class="level2">
                                                <a v-bind:href="h2.href" v-on:click="jumpTo(h2.href)">{{ h2.title }}</a>
                                                <ol>
                                                    <li v-for="h3 of h2.children" v-bind:key="h3.href" class="level3">
                                                        <a v-bind:href="h3.href" v-on:click="jumpTo(h3.href)">{{ h3.title }}</a>
                                                    </li>
                                                </ol>
                                            </li>
                                        </ol>
                                    </li>
                                </ol>
                            </v-expansion-panel-text>
                        </v-expansion-panel>
                    </v-expansion-panels>
                </div>
            </v-navigation-drawer>
            <ViewLoadingIndicator v-bind:active="isLoading" />
        </template>
        <!-- Outside the note's own template, as the view for a path with no note still answers a
             navigation away. Stay comes first and takes the focus, so Enter or Escape keeps the
             edit and only a choice made on purpose throws it away. Back goes to the guard,
             which refuses it and stays, and not to Vuetify, which would close it as Stay too
             but put the two addresses back at once, the second from where the first had not yet
             landed. -->
        <v-dialog
            v-model="leaveDialogIsVisible"
            max-width="25em"
            v-bind:close-on-back="false"
            v-bind:style="leaveAskedOverLogin ? 'z-index: 9010;' : undefined"
            v-on:after-leave="returnFocusAfterLeaveDialog"
        >
            <v-card>
                <v-card-title class="text-h5">
                    Leave without saving?
                </v-card-title>
                <v-card-text>
                    This note has changes that are not saved.
                    They will be lost if you leave.
                </v-card-text>
                <v-card-actions>
                    <v-spacer />
                    <v-btn
                        ref="stayButton"
                        variant="text"
                        v-on:click="answerLeave(false)"
                    >
                        Stay
                    </v-btn>
                    <v-btn
                        color="error"
                        variant="text"
                        v-on:click="answerLeave(true)"
                    >
                        Leave
                    </v-btn>
                </v-card-actions>
            </v-card>
        </v-dialog>
        <v-snackbar location="top" timeout="1000" v-model="showUpstreamState" v-bind:color="upstreamStateSnackbarColor">
            <template v-if="upstreamState === 'different'">
                Upstream has been modified since it was loaded.
            </template>
            <template v-else-if="upstreamState === 'deleted'">
                Upstream has been deleted.
            </template>
            <template v-else>
                This is the latest version.
            </template>
        </v-snackbar>
        <v-snackbar v-model="error" color="error" location="top" timeout="5000">{{ errorText }}</v-snackbar>
    </div>
</template>

<script lang="ts" setup>
import { ref, computed, defineAsyncComponent, watch, onMounted, onUnmounted, nextTick } from 'vue';

import {
    mdiAlert,
    mdiCheck,
    mdiCompareVertical,
    mdiContentSave,
    mdiDotsVertical,
    mdiFileDocument,
    mdiFileDocumentEdit,
    mdiFileMove,
    mdiLock,
    mdiLockOpen,
    mdiPageLayoutSidebarRight,
    mdiPencil,
    mdiReload,
    mdiRenameBox,
} from '@mdi/js';

import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter } from 'vue-router';
import type { RouteLocationNormalized } from 'vue-router';
import { useDisplay } from 'vuetify';

import axios from 'axios';
import AppBarContent from '@/components/AppBarContent.vue';
import EditableViewer from '@/components/EditableViewer.vue';
import FrontmatterSyntax from '@/components/FrontmatterSyntax.vue';
import NoteParentDialog from '@/components/NoteParentDialog.vue';
import type TableViewComponent from '@/components/TableView.vue';
import ViewLoadingIndicator from '@/components/ViewLoadingIndicator.vue';
import { ReadWithoutVersion, refusalOf, renameNote } from '@/api';
import { withoutCreationTime } from '@/note-copy';
import { hasActiveDialog, isInOverlay, isSaveKey, useShortcuts } from '@/keyboard';
import { LAGGING_RETRY_MS, useFilesStore } from '@/stores/files';
import { useConfigValue } from '@/config';
import { useFrontmatterNote } from '@/composables/frontmatterNote';
import { type Insertion, insertionOf } from '@/frontmatter-insertion';
import { takesFrontmatter } from '@/frontmatter-note';
import { frontmatterSpan } from '@/frontmatter-place';
import { frontmatterProblems } from '@/frontmatter-problems';
import { isHiddenPath, noteBreadcrumbs } from '@/note-forest';
import { useAppStore } from '@/stores/app';
import { useTablesStore } from '@/stores/tables';
import { type SoughtRow, declaringNoteOf, isTableNote, newTableNote } from '@/tables';
import { presentIn } from '@/present';

// Most notes are no table.
const TableView = defineAsyncComponent(() => import('@/components/TableView.vue'));

// Emits
const emit = defineEmits<{
    (e: 'tokenExpired', callback: () => void): void;
}>();

// Composables
const router = useRouter();
const route = useRoute();
const appStore = useAppStore();
const files = useFilesStore();
const tables = useTablesStore();

// The repeatable :path* route parameter is an array of path segments in Vue Router 4
function notePathOf(location: RouteLocationNormalized): string {
    const path = location.params.path;
    return Array.isArray(path) ? path.join('/') : (path ?? '');
}

const display = useDisplay();
const notePath = computed<string>(() => notePathOf(route));
const frontmatter = useFrontmatterNote(() => notePath.value);

// Reactive states
const text = ref('');
const initialText = ref('');
// Counts the texts the view has held, for undo to stay within one. Not the note's path, which a
// rename changes under the text it leaves in place, and a move to another note before that note's
// text is read.
const textId = ref(0);
// The path of the note the text is of, or `null` where it is no note's.
const textPath = ref<string | null>(null);
const upstreamState = ref('same');
// The version of the note that `initialText` is: the one read, or the one last saved. A save
// replaces that version and no other, and moried checks it as it writes, so what was saved
// elsewhere meanwhile -- on another device, through MCP -- is never written over unasked.
// `undefined` where moried named none, which nothing could check a save against.
let baseVersion: string | undefined = 'absent';
// The version upstream held when it was last compared, which a save the reader confirms replaces:
// what they were told of, and nothing newer still. `undefined` where it was read without one.
let upstreamVersion: string | undefined = 'absent';
const showUpstreamState = ref(false);
const rendered = ref({ metadata: null as null | { value: unknown, parseError: unknown }, content: '' });
const defaultLockScroll = useConfigValue('lock-scroll', false);
const lockScroll = ref(defaultLockScroll.value);
watch(defaultLockScroll, (value) => {
    lockScroll.value = value;
});
const noteHasUpstream = ref(false);
const editorIsVisible = ref(false);
const viewerIsVisible = ref(true);
const sidebarIsVisible = ref(false);
const sidebarPanelState = ref(["toc"]);
// Its lines of YAML are wider than a table of contents.
const syntaxIsOpen = computed(() => sidebarPanelState.value.includes('syntax') && takesFrontmatter(notePath.value));
const cursor = ref<number | null>(null);
const renameDialogIsVisible = ref(false);
const moveDialogIsVisible = ref(false);
const newName = ref(null as null | string);
// What moried says of a rename to the name typed, asked as it is typed: whether it would rename
// anything, and why not where it would be refused. moried lays a rename out, for the MCP tool as
// for this dialog, so it is asked rather than worked out here a second way. `null` until the
// answer for the name typed has come.
const renameAnswer = ref<{ name: string; renames: boolean; refusal: string | null } | null>(null);
const isLoading = ref(false);
const isSaving = ref(false);
const isRenaming = ref(false);
const notFound = ref(false);
// The note at this path could not be read. The view then holds nothing of it, and saving is off:
// it would put whatever the view held over the note it could not read, which on a move from one
// note to another was the text of the note before.
const loadFailed = ref(false);
const showConfirmationDialog = ref(false);
const leaveDialogIsVisible = ref(false);
// Asked as the reader goes back from the login, the question is drawn over it, which has a z-index of
// its own; one open already as the session expired waits under it, as any dialog does.
const leaveAskedOverLogin = ref(false);
const error = ref(false);
const errorText = ref('');
const breadcrumbsClippedLeft = ref(false);
const breadcrumbsClippedRight = ref(false);

// Set right before a note path change that we've already handled locally
// (e.g. after a rename), so the route watcher below doesn't reload the note again.
let skipNextPathWatch = false;

// Set while the view moves itself, as a rename or a first save does, which takes the edit along
// rather than leaving it behind, so the guard below lets it through unasked.
let ownNavigation = false;

// The answer the navigation waiting on the leave dialog is given, and where the focus was when it
// asked, to give back if the reader stays: Vuetify gives it back only to a dialog's activator.
let leaveAnswer: ((leave: boolean) => void) | null = null;
let focusBeforeLeaveDialog: HTMLElement | null = null;
// The browser's entry the address was at when the question was asked, as vue-router numbers them,
// and how to stop waiting for the address to come back to it.
let positionAsked: unknown = undefined;
let stopWaitingToStay: (() => void) | null = null;

// Counts the reads that fill the view, so one overtaken by a later read, as on a move from a note
// still loading to another, leaves the view to the later one rather than putting its text there.
// What is tried again after a login goes by it too, as Back leaves for another note from there.
let latestRead = 0;
let unmounted = false;

// Template Refs
const editableViewer = ref<InstanceType<typeof EditableViewer> | null>(null);
const tableView = ref<InstanceType<typeof TableViewComponent> | null>(null);
const newNameField = ref<{ focus: () => void } | null>(null);
const stayButton = ref<{ $el: HTMLElement } | null>(null);
const tocEl = ref<HTMLElement | null>(null);
const breadcrumbScroller = ref<HTMLElement | null>(null);
const breadcrumbResizeObserver = new ResizeObserver(() => {
    // Preserve a reader's scroll back toward ancestors when the viewport changes.
    if (breadcrumbsClippedRight.value) {
        updateBreadcrumbOverflow();
    }
    else {
        revealCurrentBreadcrumb();
    }
});

// Computed properties
const editorMode = computed(() => {
    if (/\.css$/i.test(notePath.value)) {
        return 'css';
    }
    else if (/\.less$/i.test(notePath.value)) {
        return 'less';
    }
    else if (/\.ya?ml$/i.test(notePath.value)) {
        return 'yaml';
    }
    else {
        return 'markdown';
    }
});

// As moried takes one, and the listing: `X.CSV` is a text like any other.
const isCsv = computed(() => notePath.value.endsWith('.csv'));

// Whether the listing, or the text as it stands, says the note declares a table. The listing says it
// before the note is read, so the table is on its way at once.
const showsTable = computed((): boolean => {
    if (isCsv.value) {
        return route.query.view !== 'text';
    }
    const listed = files.entries.find((entry) => entry.path === notePath.value);
    const metadata = isOfNoteBefore.value ? listed?.metadata : rendered.value.metadata?.value ?? listed?.metadata;
    return route.query.mode !== 'create' && !notFound.value && isTableNote({ path: notePath.value, metadata });
});

// A table is one screen, whichever of its files is asked for: its note's, which says what it is.
const declaringNote = computed(() => declaringNoteOf(notePath.value, (path) => files.entries.find((entry) => entry.path === path))?.path ?? null);

// Only the listing says whether a file named `item.2.csv` is a table by itself. Asked for before that
// is there, as its page is loaded, the whole table would be read under this name and again under its own.
const isTableKnown = computed(() => !/\.\d+\.csv$/.test(notePath.value) || files.entries.length > 0 || files.error !== null);
watch(declaringNote, (path) => {
    if (path !== null && route.query.view !== 'text') {
        void router.replace({ name: 'Note', params: { path: path.split('/') }, hash: route.hash });
    }
}, { immediate: true });

// The row a link to a table asks for, as `routeForRow` writes it.
const soughtRow = computed((): SoughtRow | undefined => {
    const { key, row, name } = route.query;
    if (typeof key === 'string') {
        return { key };
    }
    return typeof row === 'string' && typeof name === 'string' ? { row: Number(row) - 1, name } : undefined;
});

/// Takes out of the address what it asked for once, so that a reload, or Back to it, asks for it no more.
function takeFromAddress(...names: string[]): void {
    const query = { ...route.query };
    for (const name of names) {
        delete query[name];
    }
    // Let through even while the reader is asked about leaving, as they are if they moved while what
    // was asked for was under way: refused, the address would go on asking.
    ownNavigation = true;
    void router.replace({ query, hash: route.hash }).finally(() => {
        ownNavigation = false;
    });
}

// The table of a CSV file is in the one pane and its text in the other, and going between them, as Open as
// text and Back do, changes nothing else of the address.
watch(() => route.query.view, () => {
    if (isCsv.value) {
        setMode(showsTable.value ? 0 : 2);
    }
});

// The text as it was when the typing last paused, so that a word is not called a mistake before it is
// finished, as the editor's own marks wait.
const settledText = ref('');
let settling: number | undefined;
watch(text, (value) => {
    window.clearTimeout(settling);
    // Just loaded or saved, not typed.
    if (value === initialText.value) {
        settledText.value = value;
        return;
    }
    settling = window.setTimeout(() => {
        settledText.value = value;
    }, 500);
});
onUnmounted(() => window.clearTimeout(settling));

const problems = computed(() => (takesFrontmatter(notePath.value)
    ? frontmatterProblems(settledText.value, frontmatter.value, presentIn(frontmatter.value.zone))
    : []));

// `null` where there is no value to show, or one that JSON cannot write, as one that holds itself.
const metadataText = computed(() => {
    const { metadata } = rendered.value;
    if (metadata === null || metadata.parseError !== null) {
        return null;
    }
    try {
        return JSON.stringify(metadata.value, null, 2);
    }
    catch {
        return null;
    }
});

// Why the block a file that is no note opens with does not read. A note is told so where it does not.
const unreadYaml = computed(() => {
    const error = rendered.value.metadata?.parseError ?? null;
    return error === null || takesFrontmatter(notePath.value) ? null : String(error);
});

// `null` for a file no mistakes were looked for in.
const problemsText = computed(() => {
    if (!takesFrontmatter(notePath.value)) {
        return unreadYaml.value === null ? null : 'Does not read as YAML';
    }
    const { length } = problems.value;
    return length === 0 ? 'No mistakes found' : length === 1 ? '1 mistake' : `${length} mistakes`;
});

const problemsColor = computed(() => {
    if (unreadYaml.value !== null) {
        return 'error';
    }
    if (problems.value.length === 0) {
        return 'success';
    }
    return problems.value.some(({ severity }) => severity === 'error') ? 'error' : 'warning';
});

const selectedMode = computed(() => {
    if (viewerIsVisible.value && !editorIsVisible.value) {
        return 0;
    }
    else if (viewerIsVisible.value && editorIsVisible.value) {
        return 1;
    }
    else if (!viewerIsVisible.value && editorIsVisible.value) {
        return 2;
    }
});

const renderedTitle = computed(() => {
    const root = document.createElement('div');
    root.innerHTML = rendered.value.content;
    const h1 = root.querySelector('h1');
    return h1?.textContent ?? null;
});

const title = computed(() => renderedTitle.value ?? notePath.value);

// Not while renames are under way: the note may be at its new path already, and the files that go
// with it not yet, so a move or rename now would leave them to follow into a directory it no
// longer covers.
const canRename = computed(() => noteHasUpstream.value && !isRenaming.value);

// Only a note the note tree draws has a place in it to change: the application's own directories
// are laid out as their readers need, the task tree's by the tasks' UUIDs.
const canMove = computed(() => canRename.value && !isHiddenPath(notePath.value));

const breadcrumbs = computed(() => noteBreadcrumbs(
    files.entries,
    notePath.value,
    renderedTitle.value ?? notePath.value.slice(notePath.value.lastIndexOf('/') + 1),
));

const toc = computed(() => {
    const root = document.createElement('div');
    root.innerHTML = rendered.value.content;

    const toc: any = [];
    const stack = [{ level: 0, title: '/', children: toc }];
    for (const hx of [...root.children].filter(el => /^H\d+$/.test(el.tagName))) {
        const level = parseInt(hx.tagName.slice(1));

        // Find the parent of the header
        while (level <= stack[stack.length - 1].level) {
            stack.pop();
        }

        const parent = stack[stack.length - 1];
        const child = {
            level: level,
            title: (hx as HTMLElement).innerText,
            href: hx.querySelector('a.header-anchor')?.getAttribute('href'),
            children: [],
        };
        parent.children.push(child);
        stack.push(child);
    }

    return toc;
});

// The text in the view is still that of the note before, while the one the address names is read.
// Its reader has left it, so nothing of it is to save, least of all at this address, or to ask about.
const isOfNoteBefore = computed((): boolean => {
    return isLoading.value && textPath.value !== notePath.value;
});

const isModified = computed((): boolean => {
    return !isOfNoteBefore.value && text.value !== initialText.value;
});

const upstreamStateSnackbarColor = computed((): string => {
    if (upstreamState.value === 'different') {
        return 'error';
    }
    else if (upstreamState.value === 'deleted') {
        return 'warning';
    }
    else if (upstreamState.value === 'same') {
        return 'success';
    }
    else {
        throw 'Invalid upstream state!';
    }
});

const needSave = computed((): boolean => {
    if (loadFailed.value || notFound.value || isOfNoteBefore.value) {
        return false;
    }
    if (noteHasUpstream.value) {
        if (isModified.value) {
            return true;
        }
        else {
            return false;
        }
    }
    else {
        return true;
    }
});

// The answer for the name in the field, and none for an earlier one.
const newNameAnswer = computed(() => (
    renameAnswer.value !== null && renameAnswer.value.name === (newName.value ?? '').trim() ? renameAnswer.value : null
));

// Given as the field's error rather than as a rule: a rule is judged once per keystroke, before the
// answer for that keystroke has arrived, so the message would always describe the one before. The
// note's own name is no reason to complain while nothing has been typed.
const newNameMessages = computed((): string[] => {
    const refusal = newNameAnswer.value?.refusal;
    return refusal === null || refusal === undefined ? [] : [refusal];
});

// Once moried has said the name typed renames the note.
const canRenameTo = computed(() => newNameAnswer.value?.renames === true);

// Load (or initialize, in create mode) the note pointed to by the current route.
// Vue Router reuses this component instance when navigating between two routes
// that resolve to the same 'Note' route record (e.g. clicking "New note" while
// already viewing a note), so this must be re-run on route changes, not just on mount.
async function loadNoteFromRoute() {
    error.value = false;
    errorText.value = '';
    void refreshBreadcrumbListing();

    // The panes are chosen before the note is read rather than after, so a mode picked while it
    // loads stands.
    if (route.query.mode === 'create') {
        // A newly created note has no saved copy on the server yet, so the
        // save button must stay enabled regardless of leftover state from
        // whatever note was previously open in this component instance.
        noteHasUpstream.value = false;
        notFound.value = false;
        loadFailed.value = false;
        editorIsVisible.value = true;
        viewerIsVisible.value = true;

        if (route.query.template) {
            await loadTemplate(route.query.template as string);
        }
        else if (typeof route.query.table === 'string') {
            await beginTable(route.query.table);
        }
        else {
            showText(`---
tags:
events:
---

# ${notePath.value}`, notePath.value);
            // Overtakes a read still under way, which would put the note before over this one.
            latestRead += 1;
            isLoading.value = false;
            editableViewer.value?.focus();
        }
    }
    else {
        if (/\.(md|markdown)$/i.test(notePath.value) || showsTable.value) {
            // Show only viewer for files with rendering support
            editorIsVisible.value = false;
            viewerIsVisible.value = true;
        }
        else {
            // Otherwise, show only editor
            editorIsVisible.value = true;
            viewerIsVisible.value = false;
        }
        await load(notePath.value);
    }
    focusOrBlurEditor();
}

// Lifecycle hooks
onMounted(async () => {
    updatePageTitle();

    window.addEventListener('focus', notifyUpstreamState);
    window.addEventListener('focus', focusOrBlurEditor);

    window.addEventListener('beforeunload', onBeforeunload);

    await loadNoteFromRoute();
});

onUnmounted(() => {
    // Whatever is still to come is of a note left, as on a move to another.
    unmounted = true;
    latestRead += 1;

    breadcrumbResizeObserver.disconnect();

    window.removeEventListener('focus', notifyUpstreamState);
    window.removeEventListener('focus', focusOrBlurEditor);

    window.removeEventListener('beforeunload', onBeforeunload);
});

useShortcuts(handleKeydown);

// Methods
async function refreshBreadcrumbListing() {
    try {
        await files.list();
        // A just-saved parent can precede the backend's cache. Give it the same bounded retry
        // as the task and note trees, without delaying the note's own load.
        if (files.commitId === null) {
            await new Promise(resolve => setTimeout(resolve, LAGGING_RETRY_MS));
            await files.refresh();
        }
    }
    catch (cause) {
        if ((cause as { response?: { status: number } }).response?.status === 401) {
            emit('tokenExpired', refreshBreadcrumbListing);
        }
        else {
            error.value = true;
            errorText.value = String(cause);
        }
    }
}

function updateBreadcrumbOverflow() {
    const scroller = breadcrumbScroller.value;
    // Scroll offsets can be fractional while the width measurements are rounded to pixels.
    breadcrumbsClippedLeft.value = scroller !== null && scroller.scrollLeft > 1;
    breadcrumbsClippedRight.value = scroller !== null
        && scroller.scrollWidth - scroller.clientWidth - scroller.scrollLeft > 1;
}

function revealCurrentBreadcrumb() {
    const scroller = breadcrumbScroller.value;
    const current = scroller?.querySelector<HTMLElement>('[aria-current="page"] > span:last-child');
    if (scroller !== null && current) {
        const start = current.getBoundingClientRect().left - scroller.getBoundingClientRect().left
            + scroller.scrollLeft;
        // A long title needs its beginning visible, with room for the one-em fade over ancestors.
        const fadeWidth = parseFloat(getComputedStyle(scroller).fontSize);
        scroller.scrollLeft = Math.max(0, Math.min(
            start - fadeWidth,
            scroller.scrollWidth - scroller.clientWidth,
        ));
    }
    updateBreadcrumbOverflow();
}

function jumpTo(id: string) {
    editableViewer.value?.jumpTo(id);
}

function highlightVisibleTOCItems() {
    // The TOC list only exists once its expansion panel has been opened, because
    // <v-expansion-panel-text> renders its content lazily
    const list = tocEl.value;
    const viewer = editableViewer.value;
    if (list === null || viewer === null) {
        return;
    }

    for (const l1Heading of toc.value) {
        highlightTOCItem(list, viewer, l1Heading);
        for (const l2Heading of l1Heading.children) {
            highlightTOCItem(list, viewer, l2Heading);
            for (const l3Heading of l2Heading.children) {
                highlightTOCItem(list, viewer, l3Heading);
            }
        }
    }
}

function highlightTOCItem(
    list: HTMLElement,
    viewer: InstanceType<typeof EditableViewer>,
    heading: { level: number, href: string },
) {
    const target = list.querySelector<HTMLElement>(`li:has(> a[href="${heading.href}"])`);
    if (viewer.sectionIsVisible(heading)) {
        target?.classList.add('visible');
    }
    else {
        target?.classList.remove('visible');
    }
}

function onRendered({ metadata, parseError, content }: { metadata: unknown, parseError: unknown, content: string }) {
    // A note without frontmatter has neither, and no panel for it.
    rendered.value = {
        metadata: metadata === null && parseError === null ? null : { value: metadata, parseError },
        content,
    };

    updatePageTitle();
}

function updatePageTitle() {
    document.title = `${title.value} | ${import.meta.env.VITE_APP_NAME}`;
}

// How the note upstream compares with the one this text was read as, and its version there, or
// `null` where the view has gone on to another note meanwhile, whose text this one's says nothing of.
function checkUpstreamState(): Promise<'same' | 'different' | 'deleted' | null> {
    const path = notePath.value;
    const read = latestRead;
    return files.readVersion(path, noteHasUpstream.value ? baseVersion : undefined)
        .then(({ content, etag }) => {
            if (read !== latestRead) {
                return null;
            }
            upstreamVersion = etag;
            // Not sent again when it is still the version read.
            return content === null || content === initialText.value ? 'same' : 'different';
        })
        .catch(error => {
            if (read !== latestRead) {
                return null;
            }
            if (error.response?.status === 404) {
                upstreamVersion = 'absent';
                return 'deleted';
            }
            throw error;
        });
}

async function load(path: string) {
    const read = ++latestRead;
    isLoading.value = true;
    await files.readVersion(path)
    .then(async ({ content, etag }) => {
        if (read !== latestRead) {
            return;
        }
        showText(content ?? '', path);
        baseVersion = etag;
        upstreamState.value = 'same';
        noteHasUpstream.value = true;

        await editableViewer.value?.whenRendered();
        if (read !== latestRead) {
            return;
        }

        // Jump to a header if specified
        if (route.hash) {
            const anchorSelector = decodeURIComponent(route.hash);
            jumpTo(anchorSelector);
        }

        isLoading.value = false;
        notFound.value = false;
        loadFailed.value = false;
    }).catch(err => {
        if (read !== latestRead) {
            return;
        }
        if (err.response) {
            if (err.response.status === 404) {
                // Not Found
                showNoText();
                isLoading.value = false;
                notFound.value = true;
                loadFailed.value = false;
            }
            else {
                failLoad(path);
                error.value = true;
                errorText.value = err.toString();
                isLoading.value = false;
                throw err;
            }
        }
        else {
            failLoad(path);
            error.value = true;
            errorText.value = err.toString();
            isLoading.value = false;
            throw err;
        }
    });
}

// Puts the text of the note at `path` in the view, or one that is no note's for `null`.
function showText(content: string, path: string | null) {
    // The same note read again keeps what was typed in it within reach of an undo.
    if (path === null || path !== textPath.value) {
        textId.value += 1;
    }
    textPath.value = path;
    text.value = content;
    initialText.value = content;
}

function failLoad(path: string) {
    loadFailed.value = true;
    showText('', path === textPath.value ? path : null);
}

// Where the view has no text to show for its path. Left as they were, the text of the note before
// would be saved there, and its title and version taken for this one's.
function showNoText() {
    showText('', null);
    // Nothing renders on the page for a path with no note, which would say so.
    rendered.value = { metadata: null, content: '' };
    noteHasUpstream.value = false;
    updatePageTitle();
}

// Begins the note that declares a table, whose columns are worked out from the CSV file at `csv` where
// there is one. A note of that name there already keeps what it says, and is given the columns.
async function beginTable(csv: string) {
    const read = ++latestRead;
    const path = notePath.value;
    if (csv !== '') {
        isLoading.value = true;
        // The listing too, which says whether there is such a note.
        await Promise.all([tables.load(csv), files.list().catch(() => undefined)]);
        if (read !== latestRead) {
            return;
        }
    }
    const suggestion = csv === '' ? undefined : tables.of(csv).table?.suggestion;
    if (files.entries.some((entry) => entry.path === path)) {
        await addToNote(path, suggestion);
        return;
    }
    const name = path.slice(path.lastIndexOf('/') + 1).replace(/\.md$/, '');
    showText(suggestion ?? newTableNote(name), path);
    isLoading.value = false;
    editableViewer.value?.focus();
}

// Reads a note and puts the frontmatter of `suggestion` in it, left to be saved over the version read.
async function addToNote(path: string, suggestion: string | undefined) {
    const loading = load(path);
    const read = latestRead;
    await loading;
    const span = suggestion === undefined ? null : frontmatterSpan(suggestion);
    if (read !== latestRead || notFound.value || suggestion === undefined || span === null) {
        return;
    }
    const insertion = insertionOf(text.value, [], suggestion.slice(span.from, span.to).trimEnd());
    if ('refusal' in insertion) {
        error.value = true;
        errorText.value = `The note could not be given the columns: ${insertion.refusal}`;
        return;
    }
    text.value = text.value.slice(0, insertion.at) + insertion.insert + text.value.slice(insertion.at);
}

async function loadTemplate(path: string) {
    const read = ++latestRead;
    isLoading.value = true;
    await files.read(path)
    .then(async content => {
        if (read !== latestRead) {
            return;
        }
        showText(withoutCreationTime(content), notePath.value);
        editableViewer.value?.focus();

        await editableViewer.value?.whenRendered();
        if (read !== latestRead) {
            return;
        }

        isLoading.value = false;
        notFound.value = false;
    }).catch(err => {
        if (read !== latestRead) {
            return;
        }
        if (err.response) {
            if (err.response.status === 404) {
                // Not Found
                showNoText();
                isLoading.value = false;
                notFound.value = true;
            }
            else {
                showNoText();
                error.value = true;
                errorText.value = err.toString();
                isLoading.value = false;
                throw err;
            }
        }
        else {
            showNoText();
            error.value = true;
            errorText.value = err.toString();
            isLoading.value = false;
            throw err;
        }
    });
}

async function reload() {
    await load(notePath.value);
}

// Shows the panes a mode button in the app bar stands for, numbered as `selectedMode` numbers them.
function setMode(mode: number) {
    editorIsVisible.value = mode !== 0;
    viewerIsVisible.value = mode !== 2;
}

// Beside the note as it is written. On a phone the sidebar lies over the note, and gives way to it.
async function insertExample(insertion: Insertion) {
    if (display.smAndDown.value) {
        sidebarIsVisible.value = false;
    }
    if (!editorIsVisible.value) {
        setMode(display.smAndDown.value ? 2 : 1);
        await nextTick();
    }
    await editableViewer.value?.insertExample(insertion);
}

function toggleEditor() {
    if (viewerIsVisible.value) {
        if (editorIsVisible.value) {
            editorIsVisible.value = false;
        }
        else {
            editorIsVisible.value = true;
        }
    }
    else {
        if (editorIsVisible.value) {
            editorIsVisible.value = false;
            viewerIsVisible.value = true;
        }
        else {
            // Though this case shouldn't happen...
            editorIsVisible.value = true;
        }
    }

    focusOrBlurEditor();
}

function toggleViewer() {
    if (editorIsVisible.value) {
        if (viewerIsVisible.value) {
            viewerIsVisible.value = false;
        }
        else {
            viewerIsVisible.value = true;
        }
    }
    else {
        if (viewerIsVisible.value) {
            viewerIsVisible.value = false;
            editorIsVisible.value = true;
        }
        else {
            // Though this case shouldn't happen...
            viewerIsVisible.value = true;
        }
    }

    focusOrBlurEditor();
}

function focusOrBlurEditor() {
    nextTick(() => {
        if (hasActiveDialog()) {
            return;
        }
        if (editorIsVisible.value) {
            editableViewer.value?.focus();
        }
        else {
            editableViewer.value?.blur();
        }
    });
}

function notifyUpstreamState() {
    // A note being read has no text here yet to compare, as when a click on an event alarm brings
    // the window up and moves to the alarm's note at once. What the read finds is the latest.
    if (isLoading.value) {
        return;
    }
    checkUpstreamState()
        .then(state => {
            if (state !== null && (noteHasUpstream.value || state === 'different')) {
                upstreamState.value = state;
                showUpstreamState.value = true;
            }
        })
        .catch(err => {
            error.value = true;
            errorText.value = err.toString();
            throw err;
        });
}

function onBeforeunload(e: any) {
    if (isModified.value) {
        // Cancel the event
        e.preventDefault();
        e.returnValue = '';  // Chrome requires returnValue to be set
    }
    else {
        delete e['returnValue'];  // This guarantees the browser unload happens
    }
}

// A move within the app drops the view's text as a reload would, but the browser asks only before
// the page itself goes, so the view asks here.
function confirmLeave(to: RouteLocationNormalized, from: RouteLocationNormalized): boolean | Promise<boolean> {
    if (ownNavigation) {
        return true;
    }
    // One question at a time: a move made while it is open, as a second Back, is refused, and the
    // reader stays as with Stay. vue-router finishes only the latest navigation, so the move asked
    // about could no longer land, and Back and Forward have each moved the address already: handed
    // the question, the later move would leave the address on one page and the view on another.
    if (leaveAnswer !== null) {
        const removeHook = router.afterEach(() => {
            removeHook();
            stayOnceBack();
        });
        return false;
    }
    // The view is reused for another note, and a change to the query or the hash alone keeps the
    // text: only a move to another path loads anew over it. A path with no note shows no text to
    // lose.
    if ((to.name === 'Note' && notePathOf(to) === notePathOf(from)) || !isModified.value || notFound.value) {
        return true;
    }
    focusBeforeLeaveDialog = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    positionAsked = window.history.state?.position;
    leaveAskedOverLogin.value = !appStore.hasToken;
    leaveDialogIsVisible.value = true;
    void nextTick(() => {
        stayButton.value?.$el.focus();
    });
    return new Promise((resolve) => {
        leaveAnswer = resolve;
    });
}

// Once the address a refused move took has been put back where it was when the question was asked,
// before the one asked about is put back in its turn: a browser takes a move from the entry it is
// on when the move is made, so the second, made before the first had landed, could run off the end
// of the history and go nowhere.
function stayOnceBack(): void {
    if (window.history.state?.position === positionAsked) {
        answerLeave(false);
        return;
    }
    const onPopstate = (): void => {
        if (window.history.state?.position === positionAsked) {
            answerLeave(false);
        }
    };
    window.addEventListener('popstate', onPopstate);
    stopWaitingToStay = () => {
        window.removeEventListener('popstate', onPopstate);
    };
}

function answerLeave(leave: boolean): void {
    stopWaitingToStay?.();
    stopWaitingToStay = null;
    const answer = leaveAnswer;
    leaveAnswer = null;
    leaveDialogIsVisible.value = false;
    answer?.(leave);
}

// Unless something else has taken the focus meanwhile, as the search dialog does for the field it
// was opened from.
function returnFocusAfterLeaveDialog(): void {
    const element = focusBeforeLeaveDialog;
    focusBeforeLeaveDialog = null;
    if (element?.isConnected && (document.activeElement === null || document.activeElement === document.body)) {
        element.focus({ preventScroll: true });
    }
}

onBeforeRouteLeave(confirmLeave);
onBeforeRouteUpdate(confirmLeave);

function handleKeydown(e: KeyboardEvent) {
    // Not `isTyping`: the shortcuts are for the note's own editor too, which Ctrl+S saves from.
    if (isInOverlay(e)) {
        return;
    }
    if (e.key === 'e') {
        if (editorIsVisible.value) {
            // Do nothing
        }
        else {
            // Show editor
            editorIsVisible.value = true;
            nextTick(() => {
                // Focus editor
                editableViewer.value?.focus();
            });
            // Prevent 'e' from being input if editor is already focused
            e.preventDefault();
        }
    }
    else if (e.ctrlKey && e.key === 'Enter') {
        toggleEditor();
        // Otherwise the textarea of the Simple Editor also inserts a newline.
        // The rich editor swallows the key itself, see `shortcutKeymap` in
        // Editor.vue.
        e.preventDefault();
    }
    else if (e.shiftKey && e.key === 'Enter') {
        toggleViewer();
        e.preventDefault();
    }
    else if (isSaveKey(e)) {
        saveIfNeeded();
        e.preventDefault();
    }
}

// The reader has said to write over what is upstream, as they were told it is.
function confirmSave() {
    showConfirmationDialog.value = false;
    save(upstreamVersion);
}

function saveIfNeeded() {
    if (needSave.value) {
        save(noteHasUpstream.value ? baseVersion : 'absent');
    }
}

// Saves the text over the version `expected` names, or over no note for `absent`, and over nothing
// else: moried refuses where the note is at another version, and the reader is then asked. Without
// a version nothing is sent, as moried would write it whatever the note holds now: the note there
// is compared first, as for a save refused, and saved over only at the version that finds.
function save(expected: string | undefined): void {
    isSaving.value = true;
    const path = notePath.value;
    const content = text.value;
    // The view reads another note in over this one once its reader agrees to leave, save or not:
    // whatever this save then comes to is of a note the view no longer holds, and its text, version
    // and address are not that note's to take.
    const read = latestRead;
    const writing = expected === undefined
        ? Promise.reject(new ReadWithoutVersion(path))
        : files.writeNote(path, content, expected);
    void writing.then((written) => {
        if (read !== latestRead) {
            return;
        }
        // What moried wrote is not always what it was sent: it gives a new note its `created_at`,
        // and puts back the one a note had. The editor takes that text, unless more was typed
        // while the save ran: that is still to save, and the next save has the line put back.
        if (text.value === content) {
            text.value = written.content;
        }
        initialText.value = written.content;
        // moried says which version it left. Where it did not, the next save has nothing to be
        // checked against, and compares the note first.
        baseVersion = written.version;
        noteHasUpstream.value = true;
        // Its columns may be others now.
        tableView.value?.reload();
        if (Object.hasOwn(route.query, 'mode')) {
            // It would go on saying the note is still to be made, and a reload would start it afresh.
            takeFromAddress('mode', 'template', 'table');
        }
    }).catch(async (failure) => {
        // Left meanwhile: nothing to retry or ask about here.
        if (read !== latestRead) {
            tellOfNoteLeft(path, 'saved', failure, content);
            return;
        }
        if (failure instanceof ReadWithoutVersion || failure.response?.status === 412) {
            // Not at the version this text was read as -- changed, deleted, or made meanwhile where
            // there was none -- or read without one. Nothing was written, and whether to write over
            // it is the reader's to say, knowing which.
            const state = await checkUpstreamState();
            if (state === null) {
                tellOfNoteLeft(path, 'saved', failure, content);
                return;
            }
            if (upstreamVersion === undefined) {
                // Read again without its version too: still nothing a save could be checked
                // against, so the reader is told so rather than that the note changed elsewhere.
                error.value = true;
                errorText.value = String(new ReadWithoutVersion(path));
            }
            else if (state === 'same' && upstreamVersion !== expected) {
                // The same text all the same, as a note made elsewhere with what this one holds, or
                // one read without its version and unchanged since: nothing there to lose.
                save(upstreamVersion);
            }
            else {
                upstreamState.value = state === 'same' ? 'different' : state;
                showConfirmationDialog.value = true;
            }
        }
        else {
            error.value = true;
            errorText.value = refusalOf(failure) ?? String(failure);
        }
    }).catch((failure) => {
        // The comparison itself failed, so there is nothing to ask the reader about.
        error.value = true;
        errorText.value = refusalOf(failure) ?? String(failure);
    }).finally(() => {
        isSaving.value = false;
    });
}

// Says of a note its reader has left since that what they had asked of it failed, over whatever is
// shown by then. They pressed the button for it, and are not asked about leaving a new note nothing
// was typed in, so they would take it for done. `content` is the text a save did not write.
function tellOfNoteLeft(path: string, asked: 'saved' | 'renamed' | 'moved', failure: unknown, content?: string) {
    const status = axios.isAxiosError(failure) ? failure.response?.status : undefined;
    const why = status === 412
        ? 'it was changed elsewhere since it was read.'
        : refusalOf(failure) ?? String(failure);
    appStore.tellLate(`"${path}", left meanwhile, was not ${asked}: ${why}`, content);
}

function onNewNameKeydown(e: KeyboardEvent) {
    // A key an input method composes with is its own, as in the Move dialog's fields: Enter
    // confirms the reading, which moried may already have said renames the note, and Escape gives
    // it up, and is kept from Vuetify, which would close the dialog with it.
    if (e.isComposing) {
        if (e.key === 'Escape') {
            e.stopPropagation();
        }
        return;
    }
    // The Rename button is disabled until moried has said the name renames the note, and Enter has
    // to wait for the same answer.
    if (e.key === 'Enter' && canRenameTo.value) {
        rename();
        renameDialogIsVisible.value = false;
    }
}

// The name alone, without the directory: what the field shows.
function nameOf(path: string): string {
    return path.slice(path.lastIndexOf('/') + 1);
}

// The name without its extension, as a file manager selects it, so typing replaces the name and
// keeps what kind of file it is.
function selectStem(field: HTMLInputElement) {
    const dot = field.value.lastIndexOf('.');
    field.setSelectionRange(0, dot > 0 ? dot : field.value.length);
}

function onNewNameInput(typed: string | null) {
    const name = (typed ?? '').trim();
    const path = notePath.value;
    renameAnswer.value = null;
    if (name === nameOf(path)) {
        return;
    }
    // The answer for an earlier keystroke can arrive after the one for the name now typed.
    const current = () => renameDialogIsVisible.value && notePath.value === path && (newName.value ?? '').trim() === name;
    renameNote(path, name, true).then((renames) => {
        if (current()) {
            renameAnswer.value = { name, renames: renames.length > 0, refusal: null };
        }
    }).catch((failure) => {
        if (!current()) {
            return;
        }
        if (axios.isAxiosError(failure) && failure.response?.status === 401) {
            emit('tokenExpired', () => onNewNameInput(typed));
            return;
        }
        const refusal = refusalOf(failure)
            ?? (axios.isAxiosError(failure) && failure.response?.status === 404
                ? 'The note is no longer there.'
                : `Could not ask about the rename: ${failure instanceof Error ? failure.message : String(failure)}`);
        renameAnswer.value = { name, renames: false, refusal };
    });
}

// Where it stands, with the files under it: moried lays the rename out and makes it in one commit.
function rename() {
    const oldPath = notePath.value;
    const name = (newName.value ?? '').trim();
    // Once, while the dialog is open: the field keeps the focus as it closes, and Enter pressed
    // again there would ask for the same rename over, which moried answers with 404 once the first
    // has renamed the note.
    if (renameDialogIsVisible.value && canRenameTo.value) {
        void relocate(oldPath, 'renamed', async () => (await files.rename(oldPath, name))[0]?.[1] ?? null);
    }
}

// Into `folder`, the directory a note covers or a folder's, `''` for the top level, with the files
// under it: moried lays the move out and makes it in one commit.
function move(folder: string) {
    const oldPath = notePath.value;
    void relocate(oldPath, 'moved', async () => (await files.moveNote(oldPath, folder))[0]?.[1] ?? null);
}

// Gives the note at `from` another path, as `run` does, which resolves to it, or to `null` where
// the note stays, and takes the view along.
async function relocate(from: string, asked: 'renamed' | 'moved', run: () => Promise<string | null>) {
    isRenaming.value = true;
    try {
        const to = await run();
        // Only from the note itself: a reader who has gone on to another while the rename was
        // under way has its text in the view now, which would be shown as the renamed note's.
        if (to !== null && notePath.value === from) {
            // Unless there is no text of it to take along: read again meanwhile, by a reader who left
            // and came back, it may have been gone from here already.
            // A table moved may have had the files its columns name spelt anew, so it is read again,
            // unless there is an edit to take along.
            skipNextPathWatch = !isLoading.value && !notFound.value && !loadFailed.value && (isModified.value || !showsTable.value);
            textPath.value = to;
            ownNavigation = true;
            // Segments rather than a `/note/...` string, which would end the path at a `#` or a `?`.
            void router.replace({
                name: 'Note',
                params: { path: to.split('/') },
            }).finally(() => {
                ownNavigation = false;
            });
        }
    }
    catch (err) {
        // Or gone from this view and back to the note in another, which knows nothing of the asking.
        if (unmounted || notePath.value !== from) {
            tellOfNoteLeft(from, asked, err);
            return;
        }
        error.value = true;
        errorText.value = refusalOf(err) ?? String(err);
    }
    finally {
        isRenaming.value = false;
    }
}

// Watchers
watch(breadcrumbScroller, (scroller) => {
    breadcrumbResizeObserver.disconnect();
    if (scroller !== null) {
        breadcrumbResizeObserver.observe(scroller);
        // The content can grow without the viewport changing, including when fonts finish loading.
        if (scroller.firstElementChild !== null) {
            breadcrumbResizeObserver.observe(scroller.firstElementChild);
        }
    }
    revealCurrentBreadcrumb();
}, { flush: 'post' });

watch(breadcrumbs, revealCurrentBreadcrumb, { flush: 'post' });

watch(renameDialogIsVisible, async (isVisible: boolean) => {
    if (isVisible) {
        newName.value = nameOf(notePath.value);
        renameAnswer.value = null;
        // The control that opened the dialog took focus as it was pressed and still holds it,
        // so the field claims it back once the dialog has put it in the DOM. `autofocus` does
        // not survive that, and the dialog's own `after-enter` never fires.
        await nextTick();
        newNameField.value?.focus();
    }
});

// Escape or a click beside it closes it without an answer, which keeps the edit.
watch(leaveDialogIsVisible, (isVisible) => {
    if (!isVisible) {
        answerLeave(false);
    }
});

watch(toc, () => {
    highlightVisibleTOCItems();
});

watch(notePath, async (newPath, oldPath) => {
    if (skipNextPathWatch) {
        skipNextPathWatch = false;
        return;
    }
    if (newPath !== oldPath) {
        // Each was opened for the note left, and would rename, move or save the one moved to. Back
        // closes one rather than move under it, but a click on an event alarm moves.
        renameDialogIsVisible.value = false;
        moveDialogIsVisible.value = false;
        showConfirmationDialog.value = false;
        await loadNoteFromRoute();
    }
});
</script>

<style scoped lang="scss">
#note {
    position: relative;
    // The window less the layout's bars, as in the Calendar view: `100vh` pushed the bottom of both
    // panes under the edge of the window by the height of the app bar.
    height: calc(100dvh - var(--v-layout-top, 0px) - var(--v-layout-bottom, 0px));
    display: flex;
}

.note-breadcrumbs {
    overflow-x: auto;
    mask-image: linear-gradient(
        to right,
        transparent,
        black var(--breadcrumb-fade-left, 0px),
        black calc(100% - var(--breadcrumb-fade-right, 0px)),
        transparent
    );

    &.clipped-left {
        --breadcrumb-fade-left: 1em;
    }

    &.clipped-right {
        --breadcrumb-fade-right: 1em;
    }
}

.note-breadcrumb-list {
    display: flex;
    width: max-content;
    min-width: 100%;
    margin: 0;
    padding: 0;
    list-style: none;
    white-space: nowrap;

    li {
        display: flex;
        align-items: center;
        flex-shrink: 0;
    }

    .divider {
        margin-inline: 0.5em;
        opacity: 0.6;
    }

    a {
        color: inherit;
        text-decoration: none;

        &:hover {
            text-decoration: underline;
        }
    }
}

.sidebar {
}

// The drawer scrolls as one, as it always did, but a title no longer leaves with the content it
// labels: each one holds the top of the sidebar until the next arrives. The panels were sized to
// divide the drawer between them and scroll one by one, which read better and cost three rules
// that reached past Vuetify's classes into its behaviour -- how `v-show` spells a hidden text,
// which element the expand transition measures, and how tall a title is.
.sidebar-contents {
    /* Correct z-order of right sidebar's border and v-expansion-panels inside this element */
    position: relative;
    z-index: 0;
    height: 100%;
    // Scrolling here rather than in the drawer gives a sticky title a scrollport to stick to.
    // Vertical only, or a wide line would carry the titles out of the sidebar sideways.
    overflow-x: hidden;
    overflow-y: auto;

    :deep(.v-expansion-panel-title) {
        position: sticky;
        top: 0;
        z-index: 1;
        // Opaque, as the panel behind it is: the text scrolls underneath.
        background-color: rgb(var(--v-theme-surface));
    }
}

.problems {
    margin-bottom: 1em;
    padding-left: 1.5em;

    // The colours the editor gives the lines' numbers.
    .error, .warning {
        font-weight: bold;
    }

    .error {
        color: #c62828;
    }

    .warning {
        color: #9a5b00;
    }
}

.metadata-content {
    // Clipped by the sidebar otherwise, which scrolls in one direction only.
    overflow-x: auto;
}

.toc {
    ol {
        padding-left: 1.5em;
    }
}
</style>
