import type { Directive } from 'vue';

// How many images are fetched at once. moried converts so many at a time of those it has not served
// before, so any more would only wait there. An icon, which it need not convert, is fetched in a turn
// too: each asked for as its row is scrolled past would be ahead of those then in sight.
const MAX_LOADING = 4;

// The largest image moried serves as it is (`SMALL_IMAGE` in `backend/src/main.rs`).
const SMALL_IMAGE = 32 * 1024;

export interface Turn {
    src: string;
    // Whether moried has to convert it first, which may take a second. The two kinds take turns
    // apart, or the icons of a table would wait behind its photographs.
    isConverted: boolean;
}

/// Whether moried converts an image to serve it. One taken wrongly is only fetched among the others.
export function isConverted(mimeType: string, size: number): boolean {
    return size > SMALL_IMAGE || mimeType === 'image/svg+xml';
}

// The images in sight waiting for a turn, first come first served, and those loading in theirs.
const waiting = new Map<HTMLImageElement, Turn>();
const loading = new Map<HTMLImageElement, Turn>();

const turns = new WeakMap<Element, Turn>();

let observer: IntersectionObserver | null = null;

// `loading="lazy"` leaves it to the browser which images are fetched, which deems a whole page of
// them close enough to sight to fetch at once.
function observerOf(): IntersectionObserver {
    observer ??= new IntersectionObserver((entries) => {
        for (const { target, isIntersecting } of entries) {
            const image = target as HTMLImageElement;
            const turn = turns.get(image);
            if (isIntersecting && turn !== undefined) {
                waiting.set(image, turn);
            }
            else {
                waiting.delete(image);
            }
        }
        admit();
    });
    return observer;
}

function admit(): void {
    for (const [image, turn] of waiting) {
        const alike = [...loading.values()].filter((one) => one.isConverted === turn.isConverted);
        if (alike.length >= MAX_LOADING) {
            continue;
        }
        waiting.delete(image);
        observerOf().unobserve(image);
        loading.set(image, turn);
        const finish = () => {
            loading.delete(image);
            admit();
        };
        image.addEventListener('load', finish, { once: true });
        image.addEventListener('error', finish, { once: true });
        image.src = turn.src;
    }
}

/// Gives an `<img>` its address once it is in sight and has its turn. One taken away while it loads
/// keeps its turn until it has, as the request goes on without it: the service worker makes it, and is
/// not told that nobody waits any more.
export const vInTurn: Directive<HTMLImageElement, Turn> = {
    mounted(image, { value }) {
        // One the browser still holds is there at once, for a row that comes back into sight. It drops
        // those of rows long gone as it likes, so any other asks as if for the first time: taken back
        // before this returns, the address is not fetched.
        image.src = value.src;
        if (image.complete && image.naturalWidth > 0) {
            return;
        }
        image.removeAttribute('src');
        turns.set(image, value);
        observerOf().observe(image);
    },
    unmounted(image) {
        observer?.unobserve(image);
        waiting.delete(image);
    },
};
