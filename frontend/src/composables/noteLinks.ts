import { computed, watch } from 'vue';
import { useRouter, type Router } from 'vue-router';

import { apiFilesUrl } from '@/api-url';
import { encodePath } from '@/encode-path';
import { routeForMime } from '@/file-route';
import { linkedFile } from '@/note-links';
import { useFilesStore } from '@/stores/files';

// The links and images of a rendered note, which name the other files of the repository rather than
// the app's addresses for them (`linkedFile`). For `renderMarkdown`, `linkHref` gives a link the
// address of the page that shows its file, and `embedSrc` an image, a frame or the like the address
// the files API serves its file at; `followLink` follows a click on a link within the app. A note
// drawn before the listing arrives, as one opened by its address is, has its links given addresses
// again once it does, through `relink`.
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

    function embedSrc(src: string): string | undefined {
        const target = linkedFile(src, notePath());
        return target === null ? undefined : apiFilesUrl + encodePath(target.path) + target.rest;
    }

    function followLink(event: MouseEvent): void {
        followInApp(event, router);
    }

    return { linkHref, embedSrc, followLink };
}

// Follows a plain click on a link to one of the app's own pages as the app follows its own links,
// rather than loading the app afresh, which would also pass over the note page's question about
// leaving unsaved changes. A click that asks for another tab or window is the browser's, and so is
// a link within the page, which stays as it was.
function followInApp(event: MouseEvent, router: Router): void {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
        return;
    }
    const anchor = event.target instanceof Element ? event.target.closest('a') : null;
    if (!(anchor instanceof HTMLAnchorElement) || !anchor.hasAttribute('href') || anchor.hasAttribute('download')) {
        return;
    }
    if (anchor.target !== '' && anchor.target !== '_self') {
        return;
    }
    const url = new URL(anchor.href);
    if (url.origin !== window.location.origin) {
        return;
    }
    if (url.pathname === window.location.pathname && url.search === window.location.search) {
        return;
    }
    const base = router.options.history.base;
    if (!url.pathname.startsWith(`${base}/`)) {
        return;
    }
    const to = url.pathname.slice(base.length) + url.search + url.hash;
    if (router.resolve(to).matched.length === 0) {
        return;
    }
    event.preventDefault();
    void router.push(to);
}
