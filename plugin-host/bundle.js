// Build settings shared by the build and the tests.
import { readFile } from "node:fs/promises";

/** Makes stream languages keep the class names of every token, also unknown ones, and gives
 *  lines nodes of their own from classes that start with `line-`. Plugins rely on both. */
const streamTokens = {
  name: "stream-tokens",
  setup(build) {
    build.onLoad({ filter: /@codemirror\/language\/dist\/index\.js$/ }, async ({ path }) => {
      let code = await readFile(path, "utf8");
      const swap = (from, to) => { if (code.split(from).length !== 2) throw new Error(`@codemirror/language has changed: ${from}`); code = code.replace(from, () => to); };
      swap("function warnForPart(part, msg) {", "function warnForPart(part, msg) {\n    return;");
      swap("    if (!tags$1.length)\n        return 0;\n", "");
      swap("props: [styleTags({ [name]: tags$1 })]", "props: [tags$1.length ? styleTags({ [name]: tags$1 }) : [], tokenClassNodeProp.add(() => tagStr)].flat()");
      swap("let { line, end } = this.nextLine(), offset = 0, { streamParser } = this.lang;", "let { line, end } = this.nextLine(), offset = 0, { streamParser } = this.lang, lineClasses = [], lineStart = this.parsedPos, chunkSize = this.chunk.length;");
      swap("                if (token)\n                    offset = this.emitToken(this.lang.tokenTable.resolve(token)", "                if (token && token.includes('line-')) {\n                    lineClasses.push(...token.split(' ').filter(c => c.startsWith('line-')).map(c => c.slice(5)));\n                    token = token.split(' ').filter(c => !c.startsWith('line-')).join(' ');\n                }\n                if (token)\n                    offset = this.emitToken(this.lang.tokenTable.resolve(token)");
      swap("        this.parsedPos = end;\n        this.moveRangeIndex();\n        if (this.parsedPos < this.to)", "        if (lineClasses.length)\n            this.chunk.push(lineTypeID([...new Set(lineClasses)].sort()), lineStart, lineStart + line.length, this.chunk.length - chunkSize + 4);\n        this.parsedPos = end;\n        this.moveRangeIndex();\n        if (this.parsedPos < this.to)");
      code = `import { tokenClassNodeProp, lineClassNodeProp } from ${JSON.stringify(new URL("src/language.js", import.meta.url).pathname)};\n${code}
function lineTypeID(classes) {
    let name = classes.join("_"), known = byTag["line " + name];
    if (known) return known.id;
    let type = byTag["line " + name] = NodeType.define({ id: typeArray.length, name, props: [lineClassNodeProp.add(() => classes.join(" "))] });
    typeArray.push(type);
    return type.id;
}`;
      return { contents: code, loader: "js" };
    });
  },
};
export const common = { bundle: true, format: "iife", target: "es2022", plugins: [streamTokens] };
