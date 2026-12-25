// Builds the runtime and the larger libraries it loads on request into dist/.
import { build } from "esbuild";
import { copyFile, cp, mkdir } from "node:fs/promises";
import { common as shared } from "./bundle.js";

const common = { ...shared, minify: true, legalComments: "linked", logLevel: "warning" };
await mkdir("dist", { recursive: true });
await Promise.all([
  build({ ...common, entryPoints: ["src/main.js"], outfile: "dist/host.js" }),
  build({ ...common, entryPoints: ["src/host.css"], outfile: "dist/host.css" }),
  build({ ...common, stdin: { contents: 'import * as pdfjs from "pdfjs-dist"; window.pdfjsLib = pdfjs;', resolveDir: "." }, outfile: "dist/pdf.js", define: { "import.meta.url": "document.baseURI" } }),
  build({ ...common, stdin: { contents: 'import "prismjs"; import "prismjs/components/prism-python.js"; import "prismjs/components/prism-bash.js"; import "prismjs/components/prism-json.js"; import "prismjs/components/prism-typescript.js"; import "prismjs/components/prism-yaml.js"; import "prismjs/components/prism-rust.js";', resolveDir: "." }, outfile: "dist/prism.js" }),
  copyFile("node_modules/mermaid/dist/mermaid.min.js", "dist/mermaid.js"),
  copyFile("node_modules/mathjax/es5/tex-chtml-full.js", "dist/mathjax.js"),
  cp("node_modules/mathjax/es5/output/chtml/fonts/woff-v2", "dist/fonts", { recursive: true }),
  copyFile("node_modules/pdfjs-dist/build/pdf.worker.min.mjs", "dist/pdf.worker.mjs"),
]);
