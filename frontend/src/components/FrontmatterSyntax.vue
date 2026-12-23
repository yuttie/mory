<template>
    <div class="frontmatter-syntax">
        <nav
            class="crumbs"
            aria-label="Place in the frontmatter"
        >
            <template
                v-for="(crumb, index) of crumbs"
                v-bind:key="index"
            >
                <span
                    v-if="index > 0"
                    aria-hidden="true"
                > › </span>
                <button
                    type="button"
                    v-bind:aria-current="index === crumbs.length - 1 ? 'location' : undefined"
                    v-on:click="shown = crumb.path"
                >
                    {{ crumb.title }}
                </button>
            </template>
        </nav>

        <!-- Said first, so that it stays in one place as the cursor moves. -->
        <section
            v-if="help.current"
            class="current"
            aria-label="At the cursor"
        >
            <code class="key">{{ help.current.key }}</code>
            <span v-if="help.current.description">{{ help.current.description }}</span>
            <div class="forms">
                <code
                    v-for="form of help.current.forms"
                    v-bind:key="form"
                >{{ form }}</code>
            </div>
        </section>

        <template v-if="examples.length > 0">
            <h4>Examples</h4>
            <section
                v-for="example of examples"
                v-bind:key="example.title"
                v-bind:aria-label="example.title"
                class="example"
            >
                <div class="heading">
                    <span>{{ example.title }}</span>
                    <!-- Why it cannot go in is said on the button that would put it there. -->
                    <span v-bind:title="example.refusal ?? undefined">
                        <v-btn
                            size="x-small"
                            variant="tonal"
                            v-bind:disabled="example.insertion === null"
                            v-on:click="example.insertion && emit('insert', example.insertion)"
                        >
                            Insert
                        </v-btn>
                    </span>
                </div>
                <pre>{{ example.text }}</pre>
            </section>
        </template>

        <template v-if="help.keys.length > 0">
            <h4>Keys</h4>
            <dl>
                <template
                    v-for="one of help.keys"
                    v-bind:key="one.key"
                >
                    <dt>
                        <button
                            v-if="one.opens"
                            type="button"
                            v-bind:title="`How ${one.key} is written`"
                            v-on:click="shown = one.opens"
                        >
                            <code class="key">{{ one.key }}</code> ›
                        </button>
                        <code
                            v-else
                            class="key"
                        >{{ one.key }}</code>
                        <span
                            v-if="one.required"
                            class="text-medium-emphasis"
                        > required</span>
                    </dt>
                    <dd>
                        {{ one.description }}
                        <div class="forms">
                            <code
                                v-for="form of one.forms"
                                v-bind:key="form"
                            >{{ form }}</code>
                        </div>
                    </dd>
                </template>
            </dl>
        </template>

        <p
            v-if="!useSimpleEditor"
            class="text-medium-emphasis"
        >
            <kbd>{{ listKey[0] }}</kbd>+<kbd>{{ listKey[1] }}</kbd> in the frontmatter lists what can be written there.
        </p>
    </div>
</template>

<script lang="ts" setup>
// How to write a note's frontmatter, beside the note: about the place the cursor is at, until its
// reader looks at another one here.
import { computed, ref, watch } from 'vue';

import { useConfigValue } from '@/config';
import { helpFor, metadataOf, scopeAt } from '@/frontmatter-help';
import { type Insertion, insertionOf, plainText } from '@/frontmatter-insertion';
import type { FrontmatterNote } from '@/frontmatter-note';
import type { MetadataPath } from '@/metadata-shape';
import { presentIn } from '@/present';

const props = defineProps<{
    // Whether it is seen. The text changes at every key typed, and is not read again for nothing.
    active: boolean;
    text: string;
    // Where the cursor is in the text; `null` where there is none to follow.
    cursor: number | null;
    frontmatter: FrontmatterNote;
}>();

const emit = defineEmits<{
    (e: 'insert', insertion: Insertion): void;
}>();

const indentSize = useConfigValue('editor-indent-size', 2);
// It lists nothing.
const useSimpleEditor = useConfigValue('use-simple-editor', false);
const keybinding = useConfigValue('editor-keybinding', 'default');
// Emacs' bindings set the mark with Ctrl+Space, and have a key of their own for the list.
const listKey = computed(() => (keybinding.value === 'emacs' ? ['Alt', '/'] : ['Ctrl', 'Space']));

// With the line breaks the editors count offsets by, whichever the file has.
const text = computed((previous?: string) => (props.active || previous === undefined ? props.text.replace(/\r\n?/g, '\n') : previous));
const metadata = computed(() => metadataOf(text.value));
const place = computed(() => scopeAt(text.value, props.active ? props.cursor : null));

// What its reader chose to look at here, up to the next move of the cursor to another mapping.
const shown = ref<MetadataPath | null>(null);
watch(() => JSON.stringify(place.value.scope), () => {
    shown.value = null;
});

const scope = computed(() => shown.value ?? place.value.scope);
const help = computed(() => helpFor(
    scope.value,
    shown.value === null ? place.value.key : null,
    metadata.value,
    props.frontmatter.path,
    presentIn(props.frontmatter.zone),
));

const crumbs = computed(() => [
    { title: 'Frontmatter', path: [] as MetadataPath },
    // An occurrence is told by its place in the list, counted as its reader would.
    ...scope.value.map((step, index) => ({
        title: typeof step === 'number' ? `#${step + 1}` : step,
        path: scope.value.slice(0, index + 1),
    })),
]);

const examples = computed(() => {
    const unit = ' '.repeat(indentSize.value);
    return help.value.examples.map(({ title, body, into }) => {
        const found = into === null
            ? { refusal: 'Put the cursor in an event first.' }
            : insertionOf(text.value, into, body, unit);
        return {
            // A rule's is worded to follow `repeat`, as the editor offers it.
            title: title.charAt(0).toUpperCase() + title.slice(1),
            text: plainText(body, unit),
            insertion: 'refusal' in found ? null : found,
            refusal: 'refusal' in found ? found.refusal : null,
        };
    });
});
</script>

<style scoped lang="scss">
.frontmatter-syntax {
    font-size: 0.875rem;
}

.crumbs {
    margin-bottom: 8px;
    overflow-wrap: anywhere;
}

button[type="button"]:not(.v-btn) {
    padding: 0;
    border: none;
    background: none;
    color: rgb(var(--v-theme-primary));
    text-align: start;

    &:hover {
        text-decoration: underline;
    }

    &[aria-current] {
        color: inherit;
        font-weight: bold;
    }
}

h4 {
    margin: 16px 0 4px;
}

.key {
    font-weight: bold;
}

.current {
    padding: 8px;
    border-radius: 4px;
    background-color: rgba(var(--v-theme-primary), 0.08);

    .key {
        margin-right: 6px;
    }
}

.example {
    margin-bottom: 8px;

    .heading {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
    }

    pre {
        margin-top: 2px;
        padding: 4px 8px;
        border-radius: 4px;
        background-color: rgba(var(--v-theme-on-surface), 0.05);
        font-size: 0.75rem;
        overflow-x: auto;
    }
}

dd {
    margin: 0 0 8px 12px;
}

.forms {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 6px;

    code {
        padding: 0 4px;
        border-radius: 4px;
        background-color: rgba(var(--v-theme-on-surface), 0.05);
        font-size: 0.75rem;
    }
}
</style>
