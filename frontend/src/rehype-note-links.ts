import { visit } from 'unist-util-visit';
import type { Element, Root } from 'hast';
import type { Plugin, Transformer } from 'unified';
import type { VFile } from 'vfile';

declare module 'vfile' {
    interface DataMap {
        // What a link's `href` becomes, or `undefined` to leave it as written. The caller knows
        // which note it renders and where the app serves each file, and the processor, which every
        // note shares, knows neither.
        linkHref: (href: string) => string | undefined;
        // What the address of a file the page loads into itself becomes, an image's or a frame's,
        // or `undefined` to leave it as written.
        embedSrc: (src: string) => string | undefined;
    }
}

// The properties naming a file the page loads into itself rather than goes to, by element.
const EMBEDDED: Partial<Record<string, readonly string[]>> = {
    img: ['src'],
    iframe: ['src'],
    embed: ['src'],
    object: ['data'],
    video: ['src', 'poster'],
    audio: ['src'],
    source: ['src'],
    track: ['src'],
};

// Rewrites each link and each embedded file's address, raw HTML's included, as the file being
// rendered asks.
const myRehypeNoteLinks: Plugin<[], Root, Root> = (): Transformer<Root, Root> => {
    return (tree: Root, file: VFile) => {
        const { linkHref, embedSrc } = file.data;
        if (linkHref === undefined && embedSrc === undefined) {
            return;
        }
        visit(tree, 'element', (node: Element) => {
            const rewrite = node.tagName === 'a' ? linkHref : embedSrc;
            const properties = node.tagName === 'a' ? ['href'] : EMBEDDED[node.tagName] ?? [];
            if (rewrite === undefined) {
                return;
            }
            for (const property of properties) {
                const value = node.properties[property];
                if (typeof value !== 'string') {
                    continue;
                }
                const rewritten = rewrite(value);
                if (rewritten !== undefined) {
                    node.properties[property] = rewritten;
                }
            }
        });
    };
};

export default myRehypeNoteLinks;
