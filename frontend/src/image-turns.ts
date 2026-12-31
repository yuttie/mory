import type { Directive } from 'vue';

// How many images are fetched at once. moried converts so many at a time of those it has not served
// before, so any more would only wait there, and those in sight behind others scrolled past since.
const MAX_LOADING = 4;

// The images in sight waiting for a turn, first come first served, with their addresses, and those
// loading in theirs.
const waiting = new Map<HTMLImageElement, string>();
const loading = new Set<HTMLImageElement>();
// The addresses loaded before, which the browser holds: an image of one asks nobody, and is drawn at
// once as its row comes back into sight.
const loaded = new Set<string>();

const addresses = new WeakMap<Element, string>();

let observer: IntersectionObserver | null = null;

// `loading="lazy"` leaves it to the browser which images are fetched, which deems a whole page of
// them close enough to sight to fetch at once.
function observerOf(): IntersectionObserver {
    observer ??= new IntersectionObserver((entries) => {
        for (const { target, isIntersecting } of entries) {
            const image = target as HTMLImageElement;
            const address = addresses.get(image);
            if (isIntersecting && address !== undefined) {
                waiting.set(image, address);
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
    for (const [image, address] of waiting) {
        if (loading.size >= MAX_LOADING) {
            break;
        }
        waiting.delete(image);
        observerOf().unobserve(image);
        loading.add(image);
        const finish = (event: Event) => {
            if (event.type === 'load') {
                loaded.add(address);
            }
            loading.delete(image);
            admit();
        };
        image.addEventListener('load', finish, { once: true });
        image.addEventListener('error', finish, { once: true });
        image.src = address;
    }
}

/// Gives an `<img>` the address it is bound to once it is in sight and has its turn. One taken away
/// while it loads keeps its turn until it has, as the request goes on without it: the service worker
/// makes it, and is not told that nobody waits any more.
export const vInTurn: Directive<HTMLImageElement, string> = {
    mounted(image, { value }) {
        if (loaded.has(value)) {
            image.src = value;
            return;
        }
        addresses.set(image, value);
        observerOf().observe(image);
    },
    unmounted(image) {
        observer?.unobserve(image);
        waiting.delete(image);
    },
};
