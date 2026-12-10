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
    }
}

// Rewrites each link, raw HTML's included, as the file being rendered asks.
const myRehypeNoteLinks: Plugin<[], Root, Root> = (): Transformer<Root, Root> => {
    return (tree: Root, file: VFile) => {
        const linkHref = file.data.linkHref;
        if (linkHref === undefined) {
            return;
        }
        visit(tree, 'element', (node: Element) => {
            const href = node.properties.href;
            if (node.tagName === 'a' && typeof href === 'string') {
                const rewritten = linkHref(href);
                if (rewritten !== undefined) {
                    node.properties.href = rewritten;
                }
            }
        });
    };
};

export default myRehypeNoteLinks;
