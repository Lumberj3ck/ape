// Globals older plugins expect: CodeMirror 5 and i18next.
import CodeMirror from "codemirror5/lib/codemirror.js";
import "codemirror5/addon/runmode/runmode.js";
import "codemirror5/addon/mode/simple.js";
import "codemirror5/addon/mode/overlay.js";
import "codemirror5/mode/meta.js";
import "codemirror5/mode/javascript/javascript.js";
import "codemirror5/mode/css/css.js";
import "codemirror5/mode/xml/xml.js";
import "codemirror5/mode/htmlmixed/htmlmixed.js";
import "codemirror5/mode/markdown/markdown.js";
import "codemirror5/mode/python/python.js";
import "codemirror5/mode/shell/shell.js";
import "codemirror5/mode/clike/clike.js";
import "codemirror5/mode/yaml/yaml.js";
import "codemirror5/mode/sql/sql.js";
import i18next from "i18next";
import { EditorView } from "@codemirror/view";

i18next.init({ lng: "en", fallbackLng: "en", resources: { en: { translation: {} } }, showSupportNotice: false });
Object.assign(window, { CodeMirror, CodeMirrorAdapter: { commands: {}, EditorView }, i18next });
