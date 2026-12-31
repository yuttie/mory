<template>
    <div
        id="search"
        class="d-flex flex-column"
    >
        <AppBarContent>
            <v-form
                class="flex-grow-1 ms-2 me-1"
                v-on:submit.prevent="submit"
            >
                <div class="d-flex ga-2 align-center">
                    <!-- The hint is what lets a phone's action key submit at all: without one,
                         Chrome and Firefox on Android make it Next, since the mode select's input
                         is a text field after this one in the form, and Next moves the focus there
                         without sending Enter. -->
                    <v-text-field
                        ref="queryEl"
                        v-model="draftQuery"
                        variant="solo"
                        single-line
                        clearable
                        type="text"
                        label="Search"
                        autocomplete="off"
                        enterkeyhint="search"
                        hide-details="auto"
                        class="flex-grow-1"
                        v-on:click:clear="clearQuery"
                    />
                    <v-select
                        v-model="draftMode"
                        v-bind:items="modeItems"
                        item-title="title"
                        item-value="value"
                        label="Mode"
                        variant="outlined"
                        hide-details
                        class="mode-select"
                    />
                </div>
                <!-- With the mode select's input a second text field, Enter submits the form only
                     through a submit button. Enter is left to that rather than to a keydown
                     handler because the browser never submits on an Enter an IME took to confirm
                     a conversion, and `isComposing` is no guide to which Enter that was: Safari
                     sends that one after the composition has ended, and a phone's action key may
                     arrive while the word typed is still composing. -->
                <button
                    type="submit"
                    class="implicit-submit"
                    tabindex="-1"
                    aria-hidden="true"
                />
            </v-form>
        </AppBarContent>
        <v-sheet class="pb-3 px-3">
            <p class="text-caption text-medium-emphasis mt-2 mb-0">
                {{ modeHelp }}
            </p>
            <p
                v-if="draftMode !== 'grep'"
                class="text-caption text-medium-emphasis mb-0"
            >
                Syntax: terms, <code>"phrases"</code>, <code>+required</code>, <code>-excluded</code>,
                and <code>path:</code>, <code>title:</code>, or <code>body:</code> filters.
            </p>
        </v-sheet>

        <v-sheet class="px-3 pb-2">
            <v-alert
                v-if="errorText"
                type="error"
                variant="tonal"
                closable
                class="mb-2"
                v-on:click:close="errorText = ''"
            >
                {{ errorText }}
            </v-alert>
            <v-alert
                v-if="statusMessage"
                v-bind:type="statusType"
                variant="tonal"
                class="mb-2"
            >
                {{ statusMessage }}
            </v-alert>
            <v-alert
                v-for="warning of response?.warnings ?? []"
                v-bind:key="warning.code"
                type="warning"
                variant="tonal"
                class="mb-2"
            >
                {{ warning.message }}
            </v-alert>
        </v-sheet>

        <!-- No v-list: a passage is text to select, so a click in one focuses what holds it, and
             a v-list then takes the arrow keys, with Shift or without, to move to its first or
             last link. -->
        <div class="results flex-grow-1 overflow-y-auto">
            <ol
                v-if="groups.length > 0"
                class="result-list"
            >
                <li
                    v-for="group of groups"
                    v-bind:key="group.key"
                    v-bind:aria-label="group.title || group.path"
                    class="result-group"
                >
                    <v-list-item
                        v-bind:to="group.to"
                        lines="two"
                        class="result-header"
                    >
                        <v-list-item-title class="result-title">
                            {{ group.title || group.path }}
                        </v-list-item-title>
                        <v-list-item-subtitle
                            v-if="group.title"
                            class="result-meta"
                        >
                            {{ group.row === undefined ? group.path : `Row of ${group.row.table_title ?? group.row.table}` }}
                        </v-list-item-subtitle>
                    </v-list-item>
                    <a
                        v-if="/^https?:/i.test(group.row?.url ?? '')"
                        v-bind:href="group.row!.url"
                        target="_blank"
                        rel="noopener noreferrer"
                        class="result-address"
                    >{{ group.row!.url }}</a>
                    <div
                        v-for="item of group.hits"
                        v-bind:key="item.passage_id"
                        class="result-passage"
                    >
                        <v-list-item-subtitle class="result-meta">
                            <template v-if="lineLabel(item)">
                                {{ lineLabel(item) }} ·
                            </template>
                            {{ item.sources.join(' + ') }}
                        </v-list-item-subtitle>
                        <div
                            v-if="item.content_kind === 'image_description'"
                            class="text-caption text-warning mb-1"
                        >
                            AI-generated image description
                        </div>
                        <div
                            v-if="item.snippet !== ''"
                            class="result-snippet"
                        >
                            {{ item.snippet }}
                        </div>
                    </div>
                </li>
            </ol>
            <v-list-item
                v-else-if="hasSearched && !isLoading && response?.hits.length === 0"
                title="No results"
            />
        </div>

        <ViewLoadingIndicator v-bind:active="isLoading" />
    </div>
</template>

<script lang="ts" setup>
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import type { Ref } from 'vue';
import axios from 'axios';
import { type RouteLocationRaw, useRoute, useRouter } from 'vue-router';

import type {
    SearchedRow,
    SearchHit,
    SearchMode,
    SearchResponse,
    SearchStatusResponse,
} from '@/api';
import { routeForMime, routeForRow } from '@/file-route';
import { useFilesStore } from '@/stores/files';
import AppBarContent from '@/components/AppBarContent.vue';
import ViewLoadingIndicator from '@/components/ViewLoadingIndicator.vue';
import { isInOverlay, isTyping, useShortcuts } from '@/keyboard';

const emit = defineEmits<{
    (e: 'tokenExpired', callback: () => void): void;
}>();

const router = useRouter();
const route = useRoute();
const files = useFilesStore();

const modeItems: { title: string, value: SearchMode }[] = [
    { title: 'Grep', value: 'grep' },
    { title: 'Text', value: 'text' },
    { title: 'Semantic', value: 'semantic' },
    { title: 'Hybrid', value: 'hybrid' },
];
const validModes = new Set<SearchMode>(modeItems.map((item) => item.value));
const MODE_NAVIGATION_STATE = 'morySearchModeNavigation';
const draftQuery = ref('');
const draftMode = ref<SearchMode>('text');
const committedQuery = ref('');
const committedMode = ref<SearchMode>('text');
const response: Ref<SearchResponse | null> = ref(null);
const status: Ref<SearchStatusResponse | null> = ref(null);
const isLoading = ref(false);
const hasSearched = ref(false);
const errorText = ref('');
const queryEl = ref<{ focus: () => void } | null>(null);

let requestGeneration = 0;
let statusRequestGeneration = 0;
let requestController: AbortController | null = null;
let statusController: AbortController | null = null;
let pollTimer: ReturnType<typeof setTimeout> | null = null;
let mounted = false;
let lastReadyGeneration: string | null = null;
let waitingGeneration: { commit: string, request: number } | null = null;
let waitingForIndexRequest: number | null = null;
let lastSemanticState: SearchStatusResponse['semantic']['state'] | null = null;
let rerunWhenIdle = false;
let lastStatusErrorText: string | null = null;
let nextModeNavigation = 0;
const pendingModeNavigations = new Set<number>();

const modeHelp = computed(() => ({
    grep: 'Regular-expression search across every text file, including raw YAML syntax.',
    text: 'Fast local ranked search across Markdown outside .mory/ and the rows of tables that say what they are searched by, plus indexed image descriptions.',
    semantic: 'Meaning-based search of Markdown, the rows of tables that say what they are searched by, and image descriptions. Content and this query are sent to OpenAI when enabled.',
    hybrid: 'Combines local ranked Text results with Semantic similarity; falls back to Text when Semantic is unavailable.',
})[draftMode.value]);

const statusMessage = computed(() => {
    const current = status.value ?? response.value;
    if (current === null) {
        return '';
    }
    if (current.lexical.state === 'updating') {
        return 'The local Text index is updating.';
    }
    if (current.lexical.state === 'error') {
        return current.lexical.message ?? 'The local Text index encountered an error and will retry.';
    }
    if (committedMode.value === 'semantic' && current.semantic.state === 'disabled') {
        return 'Semantic search is disabled by the server administrator.';
    }
    if (['semantic', 'hybrid'].includes(committedMode.value) && current.semantic.state === 'indexing') {
        return `Semantic indexing: ${current.semantic.indexed} of ${current.semantic.total} passages ready`;
    }
    if (['semantic', 'hybrid'].includes(committedMode.value)) {
        // An image that was not described is missing from semantic search as a passage that was
        // not embedded is, but what went wrong differs, so they are counted apart.
        const { failed, failed_images: failedImages } = current.semantic;
        const gaps = [
            failed > 0 ? `${failed} ${failed === 1 ? 'passage' : 'passages'} could not be embedded` : '',
            failedImages > 0 ? `${failedImages} ${failedImages === 1 ? 'image' : 'images'} could not be described` : '',
        ].filter((gap) => gap !== '');
        if (gaps.length > 0) {
            return `${gaps.join(' and ')}; coverage is partial.`;
        }
    }
    return '';
});

const statusType = computed(() => {
    const current = status.value ?? response.value;
    return current?.lexical.state === 'error' || current?.semantic.state === 'error' ? 'error' : 'info';
});

onMounted(() => {
    mounted = true;
    document.title = `Search | ${import.meta.env.VITE_APP_NAME}`;
    pollStatus();
});

onUnmounted(() => {
    mounted = false;
    requestController?.abort();
    statusController?.abort();
    requestGeneration += 1;
    statusRequestGeneration += 1;
    if (pollTimer !== null) {
        clearTimeout(pollTimer);
    }
});

useShortcuts(handleKeydown);

function submit(): void {
    const query = draftQuery.value?.trim() ?? '';
    if (query === committedQuery.value && draftMode.value === committedMode.value) {
        execute();
        pollStatus();
        return;
    }
    router.push({ query: query ? { q: query, mode: draftMode.value } : { mode: draftMode.value } });
}

function clearQuery(): void {
    draftQuery.value = '';
    router.push({ query: { mode: draftMode.value } });
}

function modeFromRoute(value: unknown): SearchMode {
    return typeof value === 'string' && validModes.has(value as SearchMode)
        ? value as SearchMode
        : 'text';
}

async function execute(): Promise<void> {
    const query = committedQuery.value;
    const generation = ++requestGeneration;
    if (query === '') {
        requestController?.abort();
        response.value = null;
        hasSearched.value = false;
        isLoading.value = false;
        return;
    }
    requestController?.abort();
    requestController = new AbortController();
    response.value = null;
    errorText.value = '';
    isLoading.value = true;
    hasSearched.value = true;
    try {
        const found = await files.search({ query, mode: committedMode.value, limit: 50 }, requestController.signal);
        if (generation === requestGeneration) {
            response.value = found;
        }
    }
    catch (error: unknown) {
        if (axios.isCancel(error) || generation !== requestGeneration) {
            return;
        }
        if (axios.isAxiosError(error) && error.response?.status === 401) {
            emit('tokenExpired', () => {
                if (mounted) {
                    execute();
                }
            });
            return;
        }
        const code = axios.isAxiosError(error)
            ? (error.response?.data as { code?: string } | undefined)?.code
            : undefined;
        if (code === 'lexical_index_updating' || code === 'semantic_index_updating') {
            waitingForIndexRequest = generation;
            pollStatus();
        }
        errorText.value = axios.isAxiosError(error)
            ? (error.response?.data as { message?: string } | undefined)?.message ?? error.message
            : String(error);
    }
    finally {
        if (generation === requestGeneration) {
            isLoading.value = false;
            const shouldRerun = rerunWhenIdle && responseNeedsStatusRefresh();
            rerunWhenIdle = false;
            if (shouldRerun) {
                execute();
            }
        }
    }
}

function responseNeedsStatusRefresh(): boolean {
    const current = status.value;
    if (current === null || committedQuery.value === '') {
        return false;
    }
    const selectedReady = current.lexical.state === 'ready'
        && current.lexical.indexed_commit === current.commit;
    if (committedMode.value !== 'grep' && selectedReady && response.value?.commit !== current.commit) {
        return true;
    }
    return ['semantic', 'hybrid'].includes(committedMode.value)
        && current.semantic.state === 'ready'
        && response.value?.semantic.state !== 'ready';
}

async function pollStatus(): Promise<void> {
    if (!mounted) {
        return;
    }
    if (pollTimer !== null) {
        clearTimeout(pollTimer);
        pollTimer = null;
    }
    statusController?.abort();
    statusController = new AbortController();
    const generation = ++statusRequestGeneration;
    try {
        const next = await files.searchStatus(statusController.signal);
        if (generation !== statusRequestGeneration || !mounted) {
            return;
        }
        const wasReady = lastReadyGeneration;
        const previousSemanticState = lastSemanticState;
        status.value = next;
        if (lastStatusErrorText !== null && errorText.value === lastStatusErrorText) {
            errorText.value = '';
        }
        lastStatusErrorText = null;
        let shouldRerun = false;
        const selectedReady = next.lexical.state === 'ready' && next.lexical.indexed_commit === next.commit;
        const responseMatchesGeneration = response.value?.commit === next.commit;
        if (selectedReady) {
            lastReadyGeneration = next.commit;
            if (committedMode.value !== 'grep'
                && (waitingForIndexRequest === requestGeneration
                || (waitingGeneration?.commit === next.commit
                    && waitingGeneration.request === requestGeneration)
                || (wasReady !== null && wasReady !== next.commit && !responseMatchesGeneration))
                && committedQuery.value !== '') {
                shouldRerun = true;
            }
            waitingForIndexRequest = null;
            waitingGeneration = null;
        }
        else if (next.lexical.state === 'updating' && committedMode.value !== 'grep') {
            waitingGeneration = { commit: next.commit, request: requestGeneration };
        }
        lastSemanticState = next.semantic.state;
        if (previousSemanticState === 'indexing' && next.semantic.state === 'ready'
            && ['semantic', 'hybrid'].includes(committedMode.value) && committedQuery.value !== ''
            && (!responseMatchesGeneration || response.value?.semantic.state !== 'ready')) {
            shouldRerun = true;
        }
        if (shouldRerun) {
            if (isLoading.value) {
                rerunWhenIdle = true;
            }
            else {
                execute();
            }
        }
        const active = next.lexical.state === 'updating'
            || (next.semantic.state === 'indexing' && ['semantic', 'hybrid'].includes(committedMode.value));
        if (active && mounted) {
            pollTimer = setTimeout(pollStatus, 2000);
        }
    }
    catch (error: unknown) {
        if (axios.isCancel(error) || generation !== statusRequestGeneration || !mounted) {
            return;
        }
        if (axios.isAxiosError(error) && error.response?.status === 401) {
            emit('tokenExpired', pollStatus);
            return;
        }
        const message = axios.isAxiosError(error)
            ? (error.response?.data as { message?: string } | undefined)?.message ?? error.message
            : String(error);
        lastStatusErrorText = message;
        errorText.value = message;
        const semanticIndexing = status.value?.semantic.state === 'indexing'
            && ['semantic', 'hybrid'].includes(committedMode.value);
        if ((waitingForIndexRequest === requestGeneration
            || waitingGeneration?.request === requestGeneration
            || semanticIndexing) && mounted) {
            pollTimer = setTimeout(pollStatus, 2000);
        }
    }
}

function handleKeydown(event: KeyboardEvent): void {
    if (isTyping(event) || isInOverlay(event)) {
        return;
    }
    if (event.key === '/') {
        queryEl.value?.focus();
        event.preventDefault();
    }
}

interface ResultGroup {
    key: string;
    path: string;
    title: string | undefined;
    to: RouteLocationRaw;
    row: SearchedRow | undefined;
    hits: SearchHit[];
}

// Each note once, with its passages under it. A note stands where its best passage ranked, and
// its passages keep the order moried ranked them in, so the grouping reorders nothing but what
// would otherwise interleave with another note's. Every passage carries the title of the note it
// was read from, so the first one's names the note. A row of a table is a result by itself, as what
// is looked for is the row and not the file it is in.
const groups = computed<ResultGroup[]>(() => {
    const byKey = new Map<string, ResultGroup>();
    for (const hit of response.value?.hits ?? []) {
        const { path, title, row } = hit;
        const key = row === undefined ? path : `${path} ${hit.passage_id}`;
        let group = byKey.get(key);
        if (group === undefined) {
            const to = row === undefined ? routeForMime(path, hit.mime_type) : routeForRow(row, title ?? '');
            group = { key, path, title, to, row, hits: [] };
            byKey.set(key, group);
        }
        group.hits.push(hit);
    }
    return [...byKey.values()];
});

function lineLabel(hit: SearchHit): string {
    if (hit.start_line === undefined) {
        return '';
    }
    return hit.end_line !== undefined && hit.end_line !== hit.start_line
        ? `lines ${hit.start_line}–${hit.end_line}`
        : `line ${hit.start_line}`;
}

watch(
    () => [route.query.q, route.query.mode] as const,
    ([query, mode]) => {
        const nextQuery = typeof query === 'string' ? query : '';
        const nextMode = modeFromRoute(mode);
        const navigation = window.history.state?.[MODE_NAVIGATION_STATE];
        const preserveDraft = typeof navigation === 'number'
            && pendingModeNavigations.delete(navigation);
        if (!preserveDraft) {
            draftQuery.value = nextQuery;
        }
        draftMode.value = nextMode;
        committedQuery.value = nextQuery;
        committedMode.value = nextMode;
        execute();
        if (mounted) {
            pollStatus();
        }
    },
    { immediate: true },
);

watch(draftMode, (mode) => {
    if (mode !== committedMode.value) {
        const navigation = ++nextModeNavigation;
        pendingModeNavigations.add(navigation);
        router.push({
            query: committedQuery.value === ''
                ? { mode }
                : { q: committedQuery.value, mode },
            state: { [MODE_NAVIGATION_STATE]: navigation },
        }).then((failure) => {
            if (failure !== undefined) {
                pendingModeNavigations.delete(navigation);
            }
        }).catch(() => {
            pendingModeNavigations.delete(navigation);
        });
    }
});
</script>

<style scoped lang="scss">
#search {
    height: 100%;
}

// Out of sight rather than `display: none`, which some browsers have taken to mean the form has
// no submit button.
.implicit-submit {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    border: 0;
    padding: 0;
}

.mode-select {
    max-width: 10rem;

    // A phone's app bar has little room for the two, and the query needs it more than a mode name.
    @media (max-width: 599px) {
        max-width: 7rem;
    }
}

// Drawn as the v-list the results were in, and not as a v-sheet: the custom CSS a repository sets
// may restyle every sheet, and the results never were one.
.results {
    padding: 8px var(--mory-list-inset);
    background: rgba(var(--v-theme-surface));
    color: color-mix(in srgb, rgb(var(--v-theme-on-surface)) calc(var(--v-high-emphasis-opacity) * 100%), transparent);
}

.result-list {
    list-style: none;
    margin: 0;
    padding: 0;
}

.result-group:not(:last-child) {
    margin-bottom: 30px;
}

// A passage is for reading and copying, so it opts back into the selection App.vue turns off. It
// ends where its header's row does.
.result-passage {
    user-select: text;
    padding-inline: 32px var(--mory-row-inset);
}

.result-title {
    font-size: 1.5em;
}

// On a line of its own under the title, as far as it goes: an address may be longer than the page.
.result-address {
    display: block;
    margin-inline: 32px var(--mory-row-inset);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

.result-meta {
    opacity: 0.75;
}

// A passage runs to 800 tokens, too long to stand whole among the rest, so its text is capped. It
// scrolls rather than being cut: the passage no longer leads to the note, so what a cut hid could
// not be read anywhere here, yet a selection across it would still copy it unseen. The padding
// keeps inside the box what Firefox counts as overflow past a line of Japanese, a fallback font's
// glyphs reaching a pixel below the line: without it, nearly every such line scrolled by a pixel.
.result-snippet {
    max-height: 300px;
    overflow-y: auto;
    padding-block: 0.25em;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
}
</style>
