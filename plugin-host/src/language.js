import { NodeProp } from "@lezer/common";

// Exported to plugins as part of `@codemirror/language`. The build makes that library give
// every token of a stream language these, see `build.js`.
/** Space-separated class names of a token. */
export const tokenClassNodeProp = new NodeProp();
/** Space-separated class names of a whole line. */
export const lineClassNodeProp = new NodeProp();
