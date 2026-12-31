<!-- The image of a row in its form, drawn small enough to leave the fields in sight. One made smaller
     for it, such as the screenshot of a page, is shown as wide as the window has room for when it is
     pressed: over the form, which keeps what was typed. -->
<template>
    <v-dialog
        v-model="isOpen"
        fullscreen
        v-on:after-enter="whole?.focus()"
    >
        <template #activator="{ props: activator }">
            <button
                v-bind="activator"
                type="button"
                class="opener"
                v-bind:title="isShrunk ? 'Show larger' : undefined"
                v-bind:disabled="!isShrunk"
            >
                <TableImage
                    class="small"
                    v-bind:path="path"
                    v-bind:note="note"
                    v-on:load="measure"
                />
            </button>
        </template>
        <!-- With the focus, for the keys to scroll it. -->
        <div
            ref="whole"
            class="whole"
            tabindex="-1"
            v-on:click="isOpen = false"
        >
            <v-btn
                class="close"
                title="Close"
                v-bind:icon="mdiClose"
            />
            <TableImage
                v-bind:path="path"
                v-bind:note="note"
            />
        </div>
    </v-dialog>
</template>

<script lang="ts" setup>
import { ref, watch } from 'vue';

import { mdiClose } from '@mdi/js';

import TableImage from '@/components/TableImage.vue';

const props = defineProps<{
    // As `TableImage` takes them.
    path: string;
    note: string;
}>();

const whole = ref<HTMLElement | null>(null);

const isOpen = ref(false);
// Whether the image is larger than it is drawn. An icon is not, and pressing it would show no more.
const isShrunk = ref(false);
watch(() => props.path, () => {
    isShrunk.value = false;
});

function measure(event: Event): void {
    const image = event.target as HTMLImageElement;
    isShrunk.value = image.naturalWidth > image.clientWidth || image.naturalHeight > image.clientHeight;
}
</script>

<style scoped>
.opener {
    display: block;
    max-width: 100%;
    padding: 0;
    border: none;
    background: none;

    &:enabled {
        cursor: zoom-in;
    }
}

.small {
    display: block;
    max-width: 100%;
    max-height: 240px;
    margin-top: 8px;
}

/* A page is mostly read down, so a long one is as wide as there is room for and scrolls. */
.whole {
    display: flex;
    height: 100%;
    overflow: auto;
    background: rgb(var(--v-theme-surface));
    outline: none;
    cursor: zoom-out;

    img {
        max-width: 100%;
        height: auto;
        margin: auto;
    }
}

.close {
    position: fixed;
    top: 12px;
    right: 24px;
}
</style>
