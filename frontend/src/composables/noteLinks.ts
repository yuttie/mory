import { computed, watch } from 'vue';
import { useRouter } from 'vue-router';

import { routeForMime } from '@/file-route';
import { linkedFile } from '@/note-links';
import { useFilesStore } from '@/stores/files';

// The links of a rendered note, which name the other files of the repository rather than the
// app's pages for them (`linkedFile`): `linkHref` gives each the address of the page that shows its
// file, for `renderMarkdown`. A note drawn before the listing arrives, as one opened by its address
// is, has its links given addresses again once it does, through `relink`.
export function useNoteLinks(notePath: () => string | undefined, relink?: () => void) {
    const router = useRouter();
    const files = useFilesStore();
    const mimeTypes = computed(() => new Map(files.entries.map((entry) => [entry.path, entry.mime_type])));
    // Whether a link was given an address before the listing could say which view shows its file.
    let guessed = false;
    watch(() => mimeTypes.value.size > 0, (listed) => {
        if (listed && guessed) {
            guessed = false;
            relink?.();
        }
    });

    function linkHref(href: string): string | undefined {
        const target = linkedFile(href, notePath());
        if (target === null) {
            return undefined;
        }
        if (mimeTypes.value.size === 0) {
            guessed = true;
        }
        // The view a tree or a search result opens the file in. One the listing does not hold,
        // which a link to a note yet to be written names, is taken for a note.
        const mimeType = mimeTypes.value.get(target.path) ?? 'text/markdown';
        return router.resolve(routeForMime(target.path, mimeType)).href + target.rest;
    }

    return { linkHref };
}
