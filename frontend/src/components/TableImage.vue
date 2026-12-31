<!-- The image a cell of a table names, from the files API. One that cannot be drawn, as none is there or
     its file is no image, leaves its place to the slot. -->
<template>
    <img
        v-if="isListed && src !== null && src !== undrawn"
        v-bind="$attrs"
        v-bind:key="src"
        v-in-turn="{ src, isConverted: entry === undefined || isConverted(entry.mime_type, entry.size) }"
        v-bind:alt="alt"
        decoding="async"
        v-on:error="undrawn = ($event.target as HTMLImageElement).getAttribute('src')"
    >
    <slot v-else-if="isListed" />
</template>

<script lang="ts" setup>
import { computed, ref, watch } from 'vue';

import { apiFilesUrl } from '@/api-url';
import { encodePath } from '@/encode-path';
import { isConverted, vInTurn } from '@/image-turns';
import { namedFile } from '@/note-links';
import { useAppStore } from '@/stores/app';
import { useFilesStore } from '@/stores/files';

// The slot is no element to give a class to.
defineOptions({ inheritAttrs: false });

const props = defineProps<{
    // The cell as it is written.
    path: string;
    // The table's note, whose directory the path may be from.
    note: string;
    // The table as it was read. Read again, it may say so because the image is there now.
    table?: object | null;
}>();

const appStore = useAppStore();
const files = useFilesStore();

// Drawn before the listing says the versions, each image would be fetched again as it does.
const isListed = computed(() => files.entries.length > 0 || files.error !== null);
const file = computed(() => namedFile(props.path, props.note));
const entry = computed(() => (file.value === null ? undefined : files.listed(file.value)));
// With the file's version, which moried does not read: the browser goes on showing what it holds of an
// address, so an image replaced by another of its name would stay the old one until the page is loaded
// again.
const src = computed(() => {
    if (file.value === null) {
        return null;
    }
    const version = entry.value?.version;
    return apiFilesUrl + encodePath(file.value) + (version === undefined ? '' : `?version=${encodeURIComponent(version)}`);
});
const alt = computed(() => props.path.replace(/^.*\//, '').replace(/\.[^.]*$/, ''));
// The address that failed, so that another one is tried whatever became of this. It is the image's own,
// as one replaced meanwhile, by a table read again after a rename, may still fail afterwards.
const undrawn = ref<string | null>(null);
// One refused as the session expired is there after the login.
watch([() => props.table, () => appStore.token], () => {
    undrawn.value = null;
});
</script>
