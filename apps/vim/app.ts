// Pure TypeScript modal reducer for `apps/vim` (LLP 1211 D9).
//
// Runs inside Exact 3's stateless `ibex3` `RealmTemplate` carrier (~33 µs/call):
// receives `(state, key, lineText, lineCount, viewRows)` and returns
// `{ state, intents, message }`. The Rust host owns the authoritative buffer,
// undo/redo history, search index, and path-scoped file I/O.

export interface ModalState {
  mode: string; // "normal" | "insert" | "visual" | "visual_line" | "command" | "search"
  row: number;
  col: number;
  count: string;
  pending: string; // "" | "d" | "c" | "y" | "g" | "r"
  anchorRow: number;
  anchorCol: number;
  cmd: string;
  lastSearch: string;
  help: boolean;
}

export interface EditorIntent {
  kind: string;
  text: string;
  startRow: number;
  startCol: number;
  endRow: number;
  endCol: number;
  linewise: boolean;
  toInsert: boolean;
  after: boolean;
  forward: boolean;
}

export interface StepResult {
  state: ModalState;
  intents: EditorIntent[];
  message: string;
}

function emptyIntent(kind: string): EditorIntent {
  return {
    kind,
    text: "",
    startRow: 0,
    startCol: 0,
    endRow: 0,
    endCol: 0,
    linewise: false,
    toInsert: false,
    after: true,
    forward: true,
  };
}

function isWordChar(ch: string): boolean {
  const c = ch.charCodeAt(0);
  return (
    (c >= 48 && c <= 57) ||
    (c >= 65 && c <= 90) ||
    (c >= 97 && c <= 122) ||
    c === 95
  );
}

function isSpace(ch: string): boolean {
  return ch === " " || ch === "\t";
}

function printableChar(key: string): string | null {
  if (key === "Space") return " ";
  if (key.length === 1) return key;
  if (key.startsWith("Shift+") && key.length === 7) {
    return key.slice(6);
  }
  return null;
}

function clampNormalCol(col: number, lineLen: number): number {
  if (lineLen <= 0) return 0;
  if (col < 0) return 0;
  if (col >= lineLen) return lineLen - 1;
  return col;
}

function clampInsertCol(col: number, lineLen: number): number {
  if (col < 0) return 0;
  if (col > lineLen) return lineLen;
  return col;
}

function nextWordCol(line: string, col: number): number {
  const n = line.length;
  if (n === 0) return 0;
  let i = Math.min(col, n - 1);
  if (isWordChar(line[i])) {
    while (i < n && isWordChar(line[i])) i++;
  } else if (!isSpace(line[i])) {
    while (i < n && !isWordChar(line[i]) && !isSpace(line[i])) i++;
  }
  while (i < n && isSpace(line[i])) i++;
  return i;
}

function endWordCol(line: string, col: number): number {
  const n = line.length;
  if (n === 0) return 0;
  let i = Math.min(col + 1, n - 1);
  while (i < n && isSpace(line[i])) i++;
  if (i >= n) return n - 1;
  if (isWordChar(line[i])) {
    while (i + 1 < n && isWordChar(line[i + 1])) i++;
  } else {
    while (i + 1 < n && !isWordChar(line[i + 1]) && !isSpace(line[i + 1])) i++;
  }
  return i;
}

function prevWordCol(line: string, col: number): number {
  if (col <= 0 || line.length === 0) return 0;
  let i = Math.min(col - 1, line.length - 1);
  while (i > 0 && isSpace(line[i])) i--;
  if (isWordChar(line[i])) {
    while (i > 0 && isWordChar(line[i - 1])) i--;
  } else if (!isSpace(line[i])) {
    while (i > 0 && !isWordChar(line[i - 1]) && !isSpace(line[i - 1])) i--;
  }
  return i;
}

function firstNonBlank(line: string): number {
  for (let i = 0; i < line.length; i++) {
    if (!isSpace(line[i])) return i;
  }
  return 0;
}

interface MotionTarget {
  row: number;
  col: number;
  linewise: boolean;
  inclusive: boolean;
}

function applyMotion(
  key: string,
  row: number,
  col: number,
  count: number,
  hasCount: boolean,
  lineText: string,
  lineCount: number,
  viewRows: number
): MotionTarget | null {
  const maxRow = Math.max(0, lineCount - 1);
  const len = lineText.length;
  const half = Math.max(1, Math.floor(viewRows / 2));

  if (key === "h" || key === "ArrowLeft") {
    return { row, col: Math.max(0, col - count), linewise: false, inclusive: false };
  }
  if (key === "l" || key === "ArrowRight") {
    return {
      row,
      col: clampNormalCol(col + count, len),
      linewise: false,
      inclusive: false,
    };
  }
  if (key === "j" || key === "ArrowDown") {
    return {
      row: Math.min(maxRow, row + count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  if (key === "k" || key === "ArrowUp") {
    return {
      row: Math.max(0, row - count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  if (key === "0" || key === "Home") {
    return { row, col: 0, linewise: false, inclusive: false };
  }
  if (key === "^") {
    return { row, col: firstNonBlank(lineText), linewise: false, inclusive: false };
  }
  if (key === "$" || key === "End") {
    return {
      row,
      col: len > 0 ? len - 1 : 0,
      linewise: false,
      inclusive: true,
    };
  }
  if (key === "w") {
    let c = col;
    for (let k = 0; k < count; k++) {
      c = nextWordCol(lineText, c);
    }
    return { row, col: c, linewise: false, inclusive: false };
  }
  if (key === "e") {
    let c = col;
    for (let k = 0; k < count; k++) {
      c = endWordCol(lineText, c);
    }
    return { row, col: c, linewise: false, inclusive: true };
  }
  if (key === "b") {
    let c = col;
    for (let k = 0; k < count; k++) {
      c = prevWordCol(lineText, c);
    }
    return { row, col: c, linewise: false, inclusive: false };
  }
  if (key === "Shift+G") {
    const target = hasCount ? Math.min(maxRow, Math.max(0, count - 1)) : maxRow;
    return { row: target, col: 0, linewise: true, inclusive: true };
  }
  if (key === "Control+d") {
    return {
      row: Math.min(maxRow, row + half * count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  if (key === "Control+u") {
    return {
      row: Math.max(0, row - half * count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  if (key === "PageDown") {
    return {
      row: Math.min(maxRow, row + Math.max(1, viewRows - 1) * count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  if (key === "PageUp") {
    return {
      row: Math.max(0, row - Math.max(1, viewRows - 1) * count),
      col,
      linewise: true,
      inclusive: true,
    };
  }
  return null;
}

function orderRange(
  r1: number,
  c1: number,
  r2: number,
  c2: number
): [number, number, number, number] {
  if (r1 < r2 || (r1 === r2 && c1 <= c2)) {
    return [r1, c1, r2, c2];
  }
  return [r2, c2, r1, c1];
}

export function step(
  prev: ModalState,
  key: string,
  lineText: string,
  lineCount: number,
  viewRows: number
): StepResult {
  const s: ModalState = {
    mode: prev.mode,
    row: prev.row,
    col: prev.col,
    count: prev.count,
    pending: prev.pending,
    anchorRow: prev.anchorRow,
    anchorCol: prev.anchorCol,
    cmd: prev.cmd,
    lastSearch: prev.lastSearch,
    help: prev.help,
  };
  const intents: EditorIntent[] = [];
  let message = "";
  const maxRow = Math.max(0, lineCount - 1);

  // Help overlay dismissal
  if (s.help) {
    if (key === "Escape" || key === "?" || key === "q" || key === "Enter") {
      s.help = false;
    }
    return { state: s, intents, message };
  }

  // Command / Search bar input mode
  if (s.mode === "command" || s.mode === "search") {
    if (key === "Escape" || key === "Control+c") {
      s.mode = "normal";
      s.cmd = "";
      return { state: s, intents, message };
    }
    if (key === "Backspace") {
      if (s.cmd.length === 0) {
        s.mode = "normal";
      } else {
        s.cmd = s.cmd.slice(0, s.cmd.length - 1);
      }
      return { state: s, intents, message };
    }
    if (key === "Enter") {
      const entered = s.cmd;
      const wasMode = s.mode;
      s.mode = "normal";
      s.cmd = "";
      if (wasMode === "command") {
        const intent = emptyIntent("ex_command");
        intent.text = entered;
        intents.push(intent);
      } else {
        s.lastSearch = entered;
        const intent = emptyIntent("search");
        intent.text = entered;
        intent.forward = true;
        intents.push(intent);
      }
      return { state: s, intents, message };
    }
    const ch = printableChar(key);
    if (ch !== null) {
      s.cmd = s.cmd + ch;
    }
    return { state: s, intents, message };
  }

  // Insert mode
  if (s.mode === "insert") {
    if (key === "Escape" || key === "Control+c") {
      s.mode = "normal";
      s.col = clampNormalCol(Math.max(0, s.col - 1), lineText.length);
      s.count = "";
      s.pending = "";
      return { state: s, intents, message };
    }
    if (key === "Enter") {
      intents.push(emptyIntent("insert_newline"));
      s.row = s.row + 1;
      s.col = 0;
      return { state: s, intents, message };
    }
    if (key === "Backspace") {
      intents.push(emptyIntent("backspace"));
      return { state: s, intents, message };
    }
    if (key === "Delete") {
      intents.push(emptyIntent("delete_char"));
      return { state: s, intents, message };
    }
    if (key === "Tab") {
      const intent = emptyIntent("insert_char");
      intent.text = "  ";
      intents.push(intent);
      s.col = s.col + 2;
      return { state: s, intents, message };
    }
    if (key === "ArrowLeft") {
      s.col = Math.max(0, s.col - 1);
      return { state: s, intents, message };
    }
    if (key === "ArrowRight") {
      s.col = clampInsertCol(s.col + 1, lineText.length);
      return { state: s, intents, message };
    }
    if (key === "ArrowUp") {
      s.row = Math.max(0, s.row - 1);
      return { state: s, intents, message };
    }
    if (key === "ArrowDown") {
      s.row = Math.min(maxRow, s.row + 1);
      return { state: s, intents, message };
    }
    if (key === "Home") {
      s.col = 0;
      return { state: s, intents, message };
    }
    if (key === "End") {
      s.col = lineText.length;
      return { state: s, intents, message };
    }
    const ch = printableChar(key);
    if (ch !== null) {
      const intent = emptyIntent("insert_char");
      intent.text = ch;
      intents.push(intent);
      s.col = s.col + ch.length;
    }
    return { state: s, intents, message };
  }

  // Visual / Visual-line mode
  if (s.mode === "visual" || s.mode === "visual_line") {
    const linewise = s.mode === "visual_line";
    if (key === "Escape" || key === "Control+c") {
      s.mode = "normal";
      s.count = "";
      s.pending = "";
      return { state: s, intents, message };
    }
    if (key === "v" && !linewise) {
      s.mode = "normal";
      return { state: s, intents, message };
    }
    if (key === "Shift+V" && linewise) {
      s.mode = "normal";
      return { state: s, intents, message };
    }
    if (key === "d" || key === "x" || key === "c" || key === "y") {
      const [sr, sc, er, ec] = orderRange(s.anchorRow, s.anchorCol, s.row, s.col);
      const kind = key === "y" ? "yank_range" : "delete_range";
      const intent = emptyIntent(kind);
      intent.startRow = sr;
      intent.startCol = sc;
      intent.endRow = er;
      intent.endCol = ec + 1;
      intent.linewise = linewise;
      intent.toInsert = key === "c";
      intents.push(intent);
      s.row = sr;
      s.col = linewise ? 0 : sc;
      s.mode = key === "c" ? "insert" : "normal";
      s.count = "";
      s.pending = "";
      return { state: s, intents, message };
    }
    if (
      key.length === 1 &&
      key >= "0" &&
      key <= "9" &&
      (key !== "0" || s.count.length > 0)
    ) {
      if (s.count.length < 4) {
        s.count = s.count + key;
      }
      return { state: s, intents, message };
    }
    const hasCount = s.count.length > 0;
    const n = hasCount ? Math.max(1, parseInt(s.count, 10)) : 1;
    if (s.pending === "g" && key === "g") {
      s.row = hasCount ? Math.min(maxRow, n - 1) : 0;
      s.col = 0;
      s.pending = "";
      s.count = "";
      return { state: s, intents, message };
    }
    if (key === "g") {
      s.pending = "g";
      return { state: s, intents, message };
    }
    const motion = applyMotion(key, s.row, s.col, n, hasCount, lineText, lineCount, viewRows);
    if (motion !== null) {
      s.row = motion.row;
      s.col = motion.col;
      s.count = "";
      s.pending = "";
    }
    return { state: s, intents, message };
  }

  // Normal mode
  if (key === "Escape" || key === "Control+c") {
    s.count = "";
    s.pending = "";
    return { state: s, intents, message };
  }

  // Pending replace `r<char>`
  if (s.pending === "r") {
    s.pending = "";
    s.count = "";
    const ch = printableChar(key);
    if (ch !== null) {
      const intent = emptyIntent("replace_char");
      intent.text = ch;
      intents.push(intent);
    }
    return { state: s, intents, message };
  }

  // Count digit accumulator (`1`-`9`, or `0` when count already started)
  if (
    key.length === 1 &&
    key >= "0" &&
    key <= "9" &&
    (key !== "0" || s.count.length > 0)
  ) {
    if (s.count.length < 4) {
      s.count = s.count + key;
    }
    return { state: s, intents, message };
  }

  const hasCount = s.count.length > 0;
  const count = hasCount ? Math.max(1, parseInt(s.count, 10)) : 1;

  // Pending `g` prefix (`gg`)
  if (s.pending === "g") {
    s.pending = "";
    s.count = "";
    if (key === "g") {
      s.row = hasCount ? Math.min(maxRow, count - 1) : 0;
      s.col = 0;
    }
    return { state: s, intents, message };
  }

  // Pending operator (`d`, `c`, `y`)
  if (s.pending === "d" || s.pending === "c" || s.pending === "y") {
    const op = s.pending;
    s.pending = "";
    s.count = "";
    // Linewise doubled operator: `dd`, `cc`, `yy`
    if (key === op) {
      const endRow = Math.min(maxRow, s.row + count - 1);
      const intent = emptyIntent(op === "y" ? "yank_range" : "delete_range");
      intent.startRow = s.row;
      intent.startCol = 0;
      intent.endRow = endRow;
      intent.endCol = 0;
      intent.linewise = true;
      intent.toInsert = op === "c";
      intents.push(intent);
      if (op === "c") {
        s.mode = "insert";
        s.col = 0;
      }
      return { state: s, intents, message };
    }
    const motion = applyMotion(key, s.row, s.col, count, hasCount, lineText, lineCount, viewRows);
    if (motion !== null) {
      const [sr, sc, er, ec] = orderRange(s.row, s.col, motion.row, motion.col);
      const intent = emptyIntent(op === "y" ? "yank_range" : "delete_range");
      intent.startRow = sr;
      intent.startCol = sc;
      intent.endRow = er;
      intent.endCol = motion.inclusive ? ec + 1 : ec;
      intent.linewise = motion.linewise;
      intent.toInsert = op === "c";
      intents.push(intent);
      s.row = sr;
      s.col = motion.linewise ? 0 : sc;
      if (op === "c") {
        s.mode = "insert";
      }
    }
    return { state: s, intents, message };
  }

  // Operator & prefix entry
  if (key === "d" || key === "c" || key === "y" || key === "g" || key === "r") {
    s.pending = key;
    return { state: s, intents, message };
  }

  // Mode transitions
  if (key === "i") {
    s.mode = "insert";
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "a") {
    s.mode = "insert";
    s.col = clampInsertCol(s.col + (lineText.length > 0 ? 1 : 0), lineText.length);
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "Shift+I") {
    s.mode = "insert";
    s.col = firstNonBlank(lineText);
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "Shift+A") {
    s.mode = "insert";
    s.col = lineText.length;
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "o") {
    intents.push(emptyIntent("open_line_below"));
    s.mode = "insert";
    s.row = s.row + 1;
    s.col = 0;
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "Shift+O") {
    intents.push(emptyIntent("open_line_above"));
    s.mode = "insert";
    s.col = 0;
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "v") {
    s.mode = "visual";
    s.anchorRow = s.row;
    s.anchorCol = s.col;
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "Shift+V") {
    s.mode = "visual_line";
    s.anchorRow = s.row;
    s.anchorCol = 0;
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === ":") {
    s.mode = "command";
    s.cmd = "";
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "/") {
    s.mode = "search";
    s.cmd = "";
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "?") {
    s.help = true;
    s.count = "";
    return { state: s, intents, message };
  }

  // Single-key edits, paste, undo/redo, search repeat
  if (key === "x" || key === "Delete") {
    const endCol = Math.min(lineText.length, s.col + count);
    if (endCol > s.col) {
      const intent = emptyIntent("delete_range");
      intent.startRow = s.row;
      intent.startCol = s.col;
      intent.endRow = s.row;
      intent.endCol = endCol;
      intent.linewise = false;
      intent.toInsert = false;
      intents.push(intent);
    }
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "p" || key === "Shift+P") {
    const intent = emptyIntent("paste");
    intent.after = key === "p";
    intents.push(intent);
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "u") {
    for (let k = 0; k < count; k++) {
      intents.push(emptyIntent("undo"));
    }
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "Control+r") {
    for (let k = 0; k < count; k++) {
      intents.push(emptyIntent("redo"));
    }
    s.count = "";
    return { state: s, intents, message };
  }
  if (key === "n" || key === "Shift+N") {
    const intent = emptyIntent("search_next");
    intent.forward = key === "n";
    intents.push(intent);
    s.count = "";
    return { state: s, intents, message };
  }

  // Normal motions
  const motion = applyMotion(key, s.row, s.col, count, hasCount, lineText, lineCount, viewRows);
  if (motion !== null) {
    s.row = motion.row;
    s.col = motion.col;
    s.count = "";
  }
  return { state: s, intents, message };
}
