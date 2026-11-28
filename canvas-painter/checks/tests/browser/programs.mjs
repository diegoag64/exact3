import { parseCases } from "../../../../canvas/tests/cases.mjs";
import { COMPOSITE } from "../../../../canvas/recorder.js";

const rectangle = (color, w = 24, x = 8) => 'ctx.fillStyle = "' + color + '"; ctx.fillRect(' + x + ', 8, ' + w + ', 24);';
const faint = "rgba(32,64,128,0.2)";
const join = (join, limit = 10) => 'ctx.strokeStyle = "#f036bd"; ctx.lineWidth = 14; ctx.miterLimit = ' + limit + ';'
  + 'ctx.lineJoin = "' + join + '"; ctx.beginPath(); ctx.moveTo(54, 18); ctx.lineTo(18, 18); ctx.lineTo(18, 54); ctx.stroke();';
const miter = tip => 'ctx.strokeStyle = "#3060f0"; ctx.lineWidth = 6; ctx.lineJoin = "miter"; ctx.miterLimit = 20;'
  + 'ctx.beginPath(); ctx.moveTo(8, 50); ctx.lineTo(32, ' + tip + '); ctx.lineTo(56, 50); ctx.stroke();';
const clip = clipped => 'ctx.save(); ctx.beginPath(); ctx.rect(12, 12, 32, 32);'
  + (clipped ? "ctx.clip();" : "") + 'ctx.fillStyle = "cyan"; ctx.fillRect(3, 3, 53, 53); ctx.restore();';
const dashSeed = phase => 'ctx.setLineDash([6,4]); ctx.lineDashOffset=' + phase
  + '; ctx.lineWidth=6; ctx.beginPath(); ctx.moveTo(5,12); ctx.lineTo(54,12);'
  + 'ctx.moveTo(5,24); ctx.lineTo(54,24); ctx.stroke();';
const gradientSeed = at => 'const g=ctx.createLinearGradient(8.5,0,40.5,0);'
  + 'g.addColorStop(0,"black"); g.addColorStop(' + at + ',"#c06020"); g.addColorStop(1,"#402000");'
  + 'ctx.fillStyle=g; ctx.fillRect(4,6,54,25);';
const circle = r => 'ctx.fillStyle = "#208040"; ctx.beginPath(); ctx.arc(31.5, 30.25, ' + r + ', 0, 2 * Math.PI); ctx.fill();';
const width = w => 'ctx.strokeStyle = "#802040"; ctx.lineWidth = ' + w + ';'
  + 'ctx.beginPath(); ctx.moveTo(6, 10); ctx.lineTo(57, 47); ctx.stroke();';
// Two rectangles whose overlap is a thin sliver: even-odd leaves it empty.
const sliver = rule => 'ctx.fillStyle = "#101010"; ctx.beginPath(); ctx.rect(6, 10, 26.4, 40); ctx.rect(32, 10, 26, 40);'
  + 'ctx.fill("' + rule + '");';
const covered = color => 'for (let x = 6; x < 56; x += 3) { ctx.fillStyle = x % 2 ? "#d02020" : "#2020d0"; ctx.fillRect(x + 0.5, 6, 1.25, 50); }'
  + 'ctx.fillStyle = "' + color + '"; ctx.fillRect(4, 4, 56, 56);';
// Each seed draws a wrong rendering of its body; the rule must call it `differs`.
const seeds = [
  { name: "opaque-rectangle", body: rectangle("#204080"), seed: rectangle("#204080", 25) },
  { name: "faint-rectangle-pixel", body: rectangle(faint), seed: rectangle(faint, 25) },
  { name: "opaque-rectangle-quarter", body: rectangle("#204080"), seed: rectangle("#204080", 24.25) },
  { name: "faint-rectangle-quarter", body: rectangle(faint), seed: rectangle(faint, 24.25) },
  { name: "opaque-rectangle-eighth", body: rectangle("#204080"), seed: rectangle("#204080", 24.125) },
  { name: "faint-fractional-quarter", body: rectangle(faint, 24.5, 8.25), seed: rectangle(faint, 24.75, 8.25) },
  { name: "solid-interior", body: rectangle("#204080"), seed: rectangle("#204081") },
  { name: "circle-radius", body: circle(17), seed: circle(17.25) },
  { name: "stroke-width", body: width(6), seed: width(6.25) },
  { name: "miter-length", body: miter(20), seed: miter(19.75) },
  { name: "right-angle-join", body: join("miter"), seed: join("bevel") },
  { name: "rectangular-clip", body: clip(true), seed: clip(false) },
  { name: "dash-phase", body: dashSeed(2), seed: dashSeed(2.5) },
  { name: "sliver-fill-rule", body: sliver("nonzero"), seed: sliver("evenodd") },
  { name: "gradient-stop", body: gradientSeed(0.5), seed: gradientSeed(0.53) },
  { name: "opaque-overwrite", body: covered("#406080"), seed: covered("#406081") },
];

function sharedCases() {
  return parseCases()
    .filter(({ lines }) => lines.some(({ call }) =>
      /^(fill|stroke|(?:fill|stroke|clear)Rect|(?:fill|stroke)Text|drawImage|putImageData|reset)\(/.test(call ?? "")))
    .map(({ name, lines, p3 }) => ({
      p3,
      name: "recorder/" + name,
      body: "let g;\n" + lines.flatMap(({ call, throws }) => {
        if (!call) return [];
        const code = call.startsWith("g = ") ? "g = ctx." + call.slice(4)
          : call.startsWith("g.") ? call : "ctx." + call;
        if (!throws) return code + ";";
        return '{let error; try {' + code + ';} catch (e) { error = e.name; }'
          + 'if (checking && error !== ' + JSON.stringify(throws) + ') throw Error('
          + JSON.stringify(name + "/" + call + ": expected " + throws + ", got ") + ' + error); }';
      }).join("\n"),
    }));
}

const ring = 'ctx.beginPath(); ctx.rect(6, 7, 49, 46); ctx.rect(14, 17, 22, 23);';
const strokeShape = 'ctx.beginPath(); ctx.moveTo(7, 41); ctx.lineTo(27, 8); ctx.lineTo(47, 42);';
const path = angle => 'ctx.beginPath(); ctx.moveTo(8, 40); ctx.lineTo(18, 14);'
  + 'ctx.quadraticCurveTo(26, 3, 29, 30); ctx.bezierCurveTo(37, 52, 41, 2, 53, 38);'
  + 'ctx.arc(36, 36, 8, 0, ' + angle + '); ctx.closePath();';
const clipped = 'ctx.save(); ctx.beginPath(); ctx.rect(3.25, 5, 49, 43); ctx.clip(); ctx.save();'
  + 'ctx.beginPath(); ctx.ellipse(28, 26, 24, 20, 0.1, 0, 2*Math.PI); ctx.clip();';

function generated() {
  const cases = [];
  const add = (family, i, body) => cases.push({ name: family + "/" + String(i).padStart(2, "0"), body });
  let state = 0xb591ce1;
  const random = max => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return (state >>> 9) % max;
  };
  for (let i = 0; i < 16; i++) {
    const p = random(20) / 8, q = random(20) / 8;
    const rgb = [random(256), random(256), random(256)];
    const color = 'ctx.fillStyle = "rgb(' + rgb.join(",") + ')";';
    const t = 'ctx.transform(' + (1 + p / 8) + ',0.125,0.25,' + (0.8 + q / 8) + ',2,4);';
    const w = 0.75 + random(32) / 4;
    const cap = ["butt", "round", "square"][i % 3];
    const join = ["bevel", "miter", "round"][Math.floor(i / 3) % 3];
    const rule = i % 2 === 0 ? "evenodd" : "nonzero";
    const lineWith = cap => 'ctx.strokeStyle = "blue"; ctx.lineWidth = ' + w + '; ctx.lineCap = "' + cap
      + '"; ctx.lineJoin = "' + join + '"; ctx.miterLimit = ' + (1 + i / 2) + ';';
    const line = lineWith(cap);
    // Zero-length dashes draw only their caps: alternate round and square.
    const dashLine = i % 3 ? line : lineWith(["round", "square"][Math.floor(i / 3) % 2]);
    add("rectangle", i, color + 'ctx.fillRect(' + [7 + p, 8 + q, (i % 4 ? 1 : -1) * (11 + i), 20 + i].join(",") + ');');
    add("winding", i, color + t + ring + 'ctx.fill("' + rule + '");');
    add("curve-arc", i, color + path(Math.PI * (0.5 + i / 12)) + 'ctx.fill("' + rule + '");');
    add("ellipse", i, color + 'ctx.beginPath(); ctx.ellipse(30,29,22,13,' + (i / 11)
      + ',0,' + (i % 3 ? '2*Math.PI' : 'Math.PI*1.7') + '); ctx.fill();');
    add("round-rectangle", i, color + 'ctx.beginPath(); ctx.roundRect(8,7,43,' + (29 + i)
      + ',[' + p + ',{x:' + (6 + q) + ',y:' + (5 + p) + '},8]); ctx.fill();');
    add("join-cap", i, line + strokeShape + 'ctx.stroke();');
    add("current-path-transform", i, line + strokeShape + t + 'ctx.lineTo(39,32); ctx.stroke();');
    add("transformed-path2d", i, line + t + 'ctx.stroke(new Path2D("M12 23 L22 10 Q24 50 40 20"));');
    add("clip-stack", i, color + clipped + path(Math.PI) + 'ctx.fill();'
      + 'ctx.restore(); ctx.fillRect(4,4,17,17); ctx.restore(); ctx.fillRect(2,2,9,9);');
    add("coincident-clip", i, color + 'ctx.beginPath(); ctx.rect(' + (4 + p) + ',4,40,40); ctx.clip(); ctx.fill();');
    add("translucent", i, 'ctx.globalAlpha = ' + (1 + i) / 16
      + '; ctx.fillStyle = "rgba(' + rgb.join(",") + ',0.625)"; ctx.fillRect(3,4,31,32);'
      + 'ctx.fillStyle = "#c47f8a99"; ctx.fillRect(19,17,19,30);');
    add("clear-rect", i, color + 'ctx.fillRect(0,0,64,64);' + clipped
      + 'ctx.globalAlpha=0.1; ctx.globalCompositeOperation="copy";' + t + 'ctx.clearRect(0, 0, 30, 30);');
    add("bitmap-reset", i, 'ctx.fillStyle="blue"; ctx.fillRect(0,0,64,64);' + clipped
      + 'ctx.reset(); ctx.restore(); ctx.fillRect(2,2,' + (i + 8) + ',12);');
    add("copy", i, color + 'ctx.fillRect(1,1,58,57); ctx.globalCompositeOperation="copy";'
      + 'ctx.fillStyle = "#0080a0"; ctx.fillRect(' + (10 + p) + ',7,31,30);');
    add("destination-out", i, color + 'ctx.fillRect(2,2,50,50); ctx.globalCompositeOperation="destination-out";'
      + 'ctx.globalAlpha=0.5; ctx.fillRect(' + (4 + p) + ',10,31,32);');
    add("dash", i, dashLine + strokeShape + 'ctx.setLineDash([' + (i % 3 ? '8,4,3' : '0,6') + ']);'
      + 'ctx.lineDashOffset = ' + (i % 2 ? p : -q) + '; ctx.stroke();');
    const grad = [
      'createLinearGradient(12,6,41,39)',
      'createRadialGradient(24,20,4,29,28,35)',
      'createConicGradient(' + i / 3 + ',32,32)',
    ][i % 3];
    const stops = [
      'g.addColorStop(0,"red"); g.addColorStop(1,"blue");',
      'g.addColorStop(0.75,"#037ad4"); g.addColorStop(0.25,"#be3f72"); g.addColorStop(0.25,"black");',
      'g.addColorStop(0,"#ff000040"); g.addColorStop(1,"#0000ffc0");',
      'g.addColorStop(0.5,"lime");',
    ][Math.floor(i / 3) % 4];
    add("gradient", i, 'const g = ctx.' + grad + ';' + stops
      + (i % 4 === 0 ? t : '') + 'ctx.fillStyle=g; ctx.fillRect(7,7,44,43);');
  }
  // Gradients past the cases: each kind under rotation, nonuniform scale and
  // shear; radial circles that touch, nest, swap and degenerate; conic start
  // angles past a turn and negative; transparent and repeated stops.
  const kinds = [
    'createLinearGradient(50,9,13,44)', 'createLinearGradient(32,4,32.5,60)',
    'createRadialGradient(30,30,0,30,30,28)', 'createRadialGradient(20,30,12,44,30,12)',
    'createRadialGradient(36,30,26,28,30,5)', 'createRadialGradient(14,22,0,30,30,24)',
    'createRadialGradient(30,30,8,30,30,8)', 'createRadialGradient(32,32,20,45,32,7)',
    'createConicGradient(7.5,30,33)', 'createConicGradient(-2,20.5,40)',
    'createConicGradient(0,-10,70)', 'createLinearGradient(8,8,9,9)',
  ];
  const ramps = [
    'g.addColorStop(0,"rgba(255,0,0,0)"); g.addColorStop(1,"#0040ff");',
    'g.addColorStop(0,"#fff"); g.addColorStop(0.3,"#000"); g.addColorStop(0.3,"#e0a030"); g.addColorStop(1,"rgba(40,200,90,0.5)");',
    'g.addColorStop(0.4,"#20c0f0"); g.addColorStop(0.6,"#f02080");',
  ];
  const frames = ['', 'ctx.translate(32,32); ctx.rotate(0.6); ctx.translate(-32,-32);',
    'ctx.transform(1.7,0,0,0.6,-10,9);', 'ctx.transform(1,0.4,-0.3,1,4,-6);'];
  kinds.forEach((kind, i) => add("gradient-range", i, frames[i % 4] + 'const g = ctx.' + kind + ';'
    + ramps[i % 3] + 'ctx.fillStyle = g; ctx.fillRect(4,5,55,52);'));
  // Solid translucent colour past the cases: alpha below and above one half,
  // channels that premultiply to zero, over opaque, translucent and
  // transparent backgrounds, three stacked layers, and strokes.
  const grounds = ['', 'ctx.fillStyle = "#3c7a2e"; ctx.fillRect(0,0,64,64);',
    'ctx.fillStyle = "rgba(200,40,90,0.45)"; ctx.fillRect(0,0,64,64);'];
  const tints = ['rgba(250,120,30,0.08)', 'rgba(20,90,250,0.3)', 'rgba(255,255,0,0.5)',
    'rgba(10,200,140,0.51)', 'rgba(130,0,255,0.77)', 'rgba(255,255,255,0.93)'];
  tints.forEach((tint, i) => {
    for (const [j, ground] of grounds.entries()) {
      if ((i + j) % 2) continue;
      add("translucent-range", 3 * i + j, ground + 'ctx.globalAlpha = ' + [1, 0.7, 0.35][j]
        + '; ctx.fillStyle = "' + tint + '"; ctx.fillRect(6,6,36,40); ctx.fillRect(20,18,38,40);'
        + 'ctx.fillRect(12,30,20,28); ctx.strokeStyle = "' + tint + '"; ctx.lineWidth = 5;'
        + 'ctx.strokeRect(9.5,9.5,44,44);');
    }
  });
  for (const op of COMPOSITE.filter(op => !["copy", "source-over", "destination-out"].includes(op))) {
    cases.push({ name: "composite/" + op,
      body: 'ctx.fillRect(5,5,30,30); ctx.fillStyle="orange"; ctx.globalCompositeOperation='
        + JSON.stringify(op) + '; ctx.fillRect(20,20,30,30);' });
  }
  // Each fixed-function operator past the cases: an antialiased translucent
  // source over a translucent and partly opaque destination under global
  // alpha; and a gradient source and a stroke over an opaque gradient.
  const operators = ["source-atop", "destination-over", "lighter", "xor", "screen",
    "source-in", "source-out", "destination-in", "destination-atop"];
  operators.forEach((op, i) => {
    const set = 'ctx.globalCompositeOperation = "' + op + '";';
    cases.push({ name: "composite-range/" + op + "/translucent", body:
      'ctx.fillStyle = "rgba(30,90,220,0.55)"; ctx.fillRect(6.5,8.25,33.25,40);'
      + 'ctx.fillStyle = "#208040"; ctx.fillRect(30,6,26,22);' + set + 'ctx.globalAlpha = 0.8;'
      + 'ctx.fillStyle = "rgba(250,140,20,0.7)"; ctx.translate(36,34); ctx.rotate(0.4); ctx.fillRect(-19.5,-12.75,39,25.5);' });
    cases.push({ name: "composite-range/" + op + "/gradient", body:
      'let g = ctx.createLinearGradient(0,0,64,40); g.addColorStop(0,"#f0e020"); g.addColorStop(1,"#6010a0");'
      + 'ctx.fillStyle = g; ctx.fillRect(0,0,64,64);' + set
      + 'g = ctx.createRadialGradient(30,30,3,34,32,27); g.addColorStop(0,"rgba(255,255,255,0.9)");'
      + 'g.addColorStop(1,"rgba(0,160,120,0.3)"); ctx.fillStyle = g; ctx.fillRect(9.5,8,40,44.25);'
      + 'ctx.strokeStyle = "rgba(200,30,60,0.6)"; ctx.lineWidth = 3.5; ctx.beginPath();'
      + 'ctx.moveTo(5,58); ctx.lineTo(' + (40 + i) + ',4); ctx.stroke();' });
  });
  // Dashes past the cases: along arcs and cubics, across subpaths and a
  // closed seam, with every cap and join, zero-length and odd-length lists,
  // a negative offset, under nonuniform scale and shear.
  const dashPaths = [
    'ctx.arc(32,32,22,0.3,5.6);',
    'ctx.moveTo(6,50); ctx.bezierCurveTo(10,2,50,70,58,12);',
    'ctx.moveTo(6,10); ctx.lineTo(56,10); ctx.moveTo(6,24); ctx.lineTo(40,40); ctx.lineTo(56,22);',
    'ctx.rect(12.5,14,38,34);',
    'ctx.moveTo(8,54); ctx.lineTo(30,12); ctx.lineTo(54,50); ctx.closePath();',
  ];
  const dashLists = ['[7,3]', '[5,2,1]', '[0,5]', '[9,3,0,3]', '[2.5]'];
  const dashFrames = ['', 'ctx.transform(1.6,0,0,0.7,-14,10);', 'ctx.transform(1,0.35,-0.25,1,4,-5);'];
  // One case a dash rule along curves, each named: an offset, an odd list,
  // zero-length dashes with caps, a closed subpath's wrap, and a pattern
  // carried across the segments of one subpath, on arcs, ellipses, arcTo,
  // rounded rectangles, quadratics and cubics, under a nonuniform scale.
  const dashCurves = [
    ["ellipse-offset", 'ctx.setLineDash([6,3]); ctx.lineDashOffset = 1.5; ctx.beginPath(); ctx.ellipse(32,32,24,13,0.4,0,5.5); ctx.stroke();'],
    ["circle-wrap", 'ctx.setLineDash([5,3]); ctx.beginPath(); ctx.arc(32,32,20,0,2*Math.PI); ctx.closePath(); ctx.stroke();'],
    ["arc-to-across-segments", 'ctx.setLineDash([4,2]); ctx.beginPath(); ctx.moveTo(6,54); ctx.lineTo(6,20); ctx.arcTo(6,6,20,6,14); ctx.lineTo(58,6); ctx.arcTo(58,40,30,40,10); ctx.stroke();'],
    ["round-rect-odd", 'ctx.setLineDash([7,2,3]); ctx.beginPath(); ctx.roundRect(8,9,48,44,[14,6,18,3]); ctx.stroke();'],
    ["quadratic-odd", 'ctx.setLineDash([3,2,1]); ctx.beginPath(); ctx.moveTo(6,56); ctx.quadraticCurveTo(30,-20,58,52); ctx.stroke();'],
    ["cubic-scaled-negative-offset", 'ctx.transform(1.7,0,0,0.6,-10,14); ctx.setLineDash([6,4]); ctx.lineDashOffset = -3; ctx.beginPath(); ctx.moveTo(8,70); ctx.bezierCurveTo(14,-10,30,90,40,8); ctx.stroke();'],
    ["arc-zero-length-round", 'ctx.lineCap = "round"; ctx.setLineDash([0,6]); ctx.beginPath(); ctx.arc(32,32,22,0.2,4.9); ctx.stroke();'],
    ["arc-zero-length-square-scaled", 'ctx.transform(0.8,0.3,-0.2,1.3,8,-6); ctx.lineCap = "square"; ctx.setLineDash([0,7]); ctx.beginPath(); ctx.arc(32,28,18,0,5); ctx.stroke();'],
  ];
  for (const [name, body] of dashCurves) {
    cases.push({ name: "dash-curve/" + name, body: 'ctx.strokeStyle = "#2a50c8"; ctx.lineWidth = 3.5;' + body });
  }
  for (let i = 0; i < 12; i++) {
    add("dash-range", i, dashFrames[i % 3] + 'ctx.strokeStyle = "#2a50c8"; ctx.lineWidth = ' + [3, 4.5, 6][i % 3]
      + '; ctx.lineCap = "' + ["butt", "round", "square"][i % 3] + '"; ctx.lineJoin = "'
      + ["miter", "round", "bevel"][Math.floor(i / 3) % 3] + '"; ctx.setLineDash(' + dashLists[i % 5]
      + '); ctx.lineDashOffset = ' + [0, 2.5, -4, 11][i % 4] + '; ctx.beginPath();' + dashPaths[i % 5] + 'ctx.stroke();');
  }
  // Unblurred shadows past the cases: fills, strokes and paths; opaque and
  // translucent shadow colours over a ground; fractional and negative
  // offsets; under a rotation, which the offset ignores; under a clip and
  // global alpha.
  const shadowShapes = ['ctx.fillRect(10,12,30,24);', 'ctx.lineWidth = 4; ctx.strokeRect(12.5,10.5,32,30);',
    'ctx.beginPath(); ctx.moveTo(12,40); ctx.lineTo(30,8); ctx.lineTo(50,42); ctx.closePath(); ctx.fill();',
    'ctx.beginPath(); ctx.ellipse(30,28,18,11,0.3,0,2*Math.PI); ctx.fill();'];
  const shadowStates = [
    'ctx.shadowColor = "#202080"; ctx.shadowOffsetX = 4; ctx.shadowOffsetY = 5;',
    'ctx.shadowColor = "rgba(200,30,30,0.5)"; ctx.shadowOffsetX = -3.5; ctx.shadowOffsetY = 2.25;',
    'ctx.fillStyle = "#e0e0e0"; ctx.fillRect(0,0,64,64); ctx.shadowColor = "rgba(0,0,0,0.6)"; ctx.shadowOffsetY = 6;',
    'ctx.translate(32,32); ctx.rotate(0.5); ctx.translate(-32,-32); ctx.shadowColor = "teal"; ctx.shadowOffsetX = 6;',
    'ctx.beginPath(); ctx.rect(6,6,40,30); ctx.clip(); ctx.globalAlpha = 0.7; ctx.shadowColor = "orange"; ctx.shadowOffsetX = 5; ctx.shadowOffsetY = 5;',
  ];
  for (let i = 0; i < 10; i++) {
    add("shadow-range", i, shadowStates[i % 5] + 'ctx.fillStyle = ctx.strokeStyle = "rgba(40,120,60,'
      + (i % 2 ? 0.8 : 1) + ')";' + shadowShapes[i % 4]);
  }
  // putImageData past the cases: every alpha from 0 to 255 over drawn
  // content, dirty rectangles with negative sizes, partly off the canvas,
  // and under a clip, matrix and global alpha it ignores.
  const data = 'const d = ctx.createImageData(24, 20); for (let i = 0; i < 480; i++) {'
    + 'd.data[4*i] = (i * 37) % 256; d.data[4*i+1] = (i * 11) % 256; d.data[4*i+2] = 255 - i % 256;'
    + 'd.data[4*i+3] = (i * 53) % 256; }';
  const puts = ['ctx.putImageData(d, 8, 9);', 'ctx.putImageData(d, 30, 20, 4, 3, 15, 12);',
    'ctx.putImageData(d, 20, 30, 20, 18, -12, -10);', 'ctx.putImageData(d, -9, 50);',
    'ctx.putImageData(d, 52.7, -6.2);'];
  const putStates = ['', 'ctx.beginPath(); ctx.rect(10,10,20,20); ctx.clip(); ctx.setTransform(1.5,0.3,0,1.2,4,4);'
    + 'ctx.globalAlpha = 0.4; ctx.globalCompositeOperation = "xor"; ctx.shadowColor = "red"; ctx.shadowOffsetX = 3;'];
  for (let i = 0; i < 10; i++) {
    add("put-range", i, 'ctx.fillStyle = "#406080"; ctx.fillRect(4,4,50,50);' + data + putStates[i % 2] + puts[i % 5]);
  }
  // Geometry past the cases: two shapes sharing an antialiased edge (each
  // composited alone, as both rasterisers do); a path at a huge scale and a
  // huge path at a tiny one; self-crossing under shear in both rules; miter
  // limits on each side of the join's ratio; a clip of a clip under rotation.
  cases.push(
    { name: "geometry-range/shared-edge", body: 'ctx.fillStyle = "#3050d0"; ctx.beginPath(); ctx.moveTo(8,8);'
      + 'ctx.lineTo(56,13.3); ctx.lineTo(9,55); ctx.fill(); ctx.beginPath(); ctx.moveTo(56,13.3); ctx.lineTo(57,58);'
      + 'ctx.lineTo(9,55); ctx.fill();' },
    { name: "geometry-range/huge-scale", body: 'ctx.setTransform(4096,0,0,4096,-40950,-40950);'
      + 'ctx.fillStyle = "#802080"; ctx.beginPath(); ctx.arc(10.0045,10.0045,0.006,0,2*Math.PI); ctx.fill();' },
    { name: "geometry-range/tiny-scale", body: 'ctx.setTransform(1/4096,0,0,1/4096,2,3);'
      + 'ctx.fillStyle = "#208080"; ctx.fillRect(4096*3.5,4096*4.25,4096*50,4096*41.5);' },
    ...["nonzero", "evenodd"].map(rule => ({ name: "geometry-range/sheared-crossing-" + rule,
      body: 'ctx.transform(1,0.3,-0.45,0.9,14,-2); ctx.beginPath(); ctx.moveTo(30,4); ctx.lineTo(48,58);'
        + 'ctx.lineTo(2,20); ctx.lineTo(58,22); ctx.lineTo(12,56); ctx.closePath(); ctx.fill("' + rule + '");' })),
    ...[1.52, 1.53].map((limit, i) => ({ name: "geometry-range/miter-limit-" + i,
      body: 'ctx.lineWidth = 6; ctx.miterLimit = ' + limit + '; ctx.beginPath(); ctx.moveTo(6,50);'
        + 'ctx.lineTo(32,20); ctx.lineTo(58,50); ctx.stroke();' })),
    { name: "geometry-range/rotated-clip-of-clip", body: 'ctx.translate(32,32); ctx.rotate(0.35); ctx.translate(-32,-32);'
      + 'ctx.beginPath(); ctx.rect(8.5,6.25,44,40); ctx.clip(); ctx.beginPath(); ctx.arc(34,36,22,0,2*Math.PI); ctx.clip();'
      + 'ctx.fillStyle = "#c08020"; ctx.fillRect(0,0,64,64);' },
  );
  // Images past the cases: each drawImage form, smoothing off and on, source
  // rectangles inside and outside the image, negative sizes, a rotation with
  // global alpha; patterns in each repetition, under a pattern matrix and
  // the author matrix, stroked, smoothed and not.
  const ground = 'ctx.fillStyle = "#d8e0f0"; ctx.fillRect(0,0,64,64);';
  const sharp = 'ctx.imageSmoothingEnabled = false;';
  [
    'ctx.drawImage(tile, 10, 12);',
    sharp + 'ctx.drawImage(tile, 8, 8, 30, 30);',
    'ctx.drawImage(tile, 8, 8, 30, 30);',
    sharp + 'ctx.drawImage(tile, 0, 0, 1, 2, 6, 6, 20, 40);',
    sharp + 'ctx.drawImage(tile, -1, -1, 3, 3, 6, 6, 45, 45);',
    sharp + 'ctx.globalAlpha = 0.6; ctx.translate(32,32); ctx.rotate(0.4); ctx.drawImage(tile, -20, -20, 40, 40);',
    'ctx.imageSmoothingQuality = "high"; ctx.drawImage(tile, 7.5, 9.25, 41, 33);',
    sharp + 'ctx.drawImage(tile, 40, 44, -24, -30);',
  ].forEach((draw, i) => add("image-range", i, ground + draw));
  [
    'let p = ctx.createPattern(tile, "repeat"); ctx.fillStyle = p; ctx.fillRect(5,5,50,50);',
    'let p = ctx.createPattern(tile, "repeat-x"); ctx.fillStyle = p; ctx.fillRect(1,0,50,50);',
    'let p = ctx.createPattern(tile, "repeat-y"); ctx.fillStyle = p; ctx.fillRect(0,1,50,50);',
    'let p = ctx.createPattern(tile, "no-repeat"); ctx.translate(20.5, 10); ctx.fillStyle = p; ctx.fillRect(-10,-5,40,40);',
    sharp + 'let p = ctx.createPattern(tile, "repeat"); p.setTransform({a:3,b:0,c:0,d:3,e:1,f:1}); ctx.fillStyle = p; ctx.fillRect(4,4,56,56);',
    'let p = ctx.createPattern(tile, "repeat"); p.setTransform({a:3,b:0,c:0,d:3,e:1,f:1}); ctx.fillStyle = p; ctx.fillRect(4,4,56,56);',
    sharp + 'let p = ctx.createPattern(tile, "repeat"); ctx.translate(32,32); ctx.rotate(0.5); ctx.strokeStyle = p;'
      + 'ctx.lineWidth = 9; ctx.strokeRect(-20,-20,40,40);',
    sharp + 'let p = ctx.createPattern(tile, "repeat"); ctx.scale(4, 4); ctx.fillStyle = p; ctx.fillRect(1,1,14,14);',
  ].forEach((draw, i) => add("pattern-range", i, ground + draw));
  // Blurred shadows: blurs from one to twelve on rectangles, a path and a
  // stroke, offset and not, opaque and translucent, under a rotation.
  [1, 2, 4.5, 8, 12].forEach((blur, i) => {
    add("shadow-blur-range", i, 'ctx.shadowColor = "' + ["#203080", "rgba(180,20,40,0.6)"][i % 2] + '";'
      + 'ctx.shadowBlur = ' + blur + '; ctx.shadowOffsetX = ' + [0, 3, -4, 5, 2][i] + '; ctx.shadowOffsetY = '
      + [0, 4, 3, -2, 6][i] + '; ctx.fillStyle = "#30a050";' + shadowShapes[i % 4]);
  });
  add("shadow-blur-range", 5, 'ctx.translate(32,32); ctx.rotate(0.6); ctx.translate(-32,-32);'
    + 'ctx.shadowColor = "black"; ctx.shadowBlur = 6; ctx.shadowOffsetY = 4; ctx.fillStyle = "#e0c040"; ctx.fillRect(14,16,34,26);');
  for (const op of ["xor", "source-in"]) {
    cases.push({ name: "composite-range/" + op + "/clipped", body: 'ctx.fillStyle = "#c03060"; ctx.fillRect(4,4,40,40);'
      + 'ctx.beginPath(); ctx.ellipse(32,32,24,17,0.3,0,2*Math.PI); ctx.clip(); ctx.globalCompositeOperation = "' + op + '";'
      + 'ctx.fillStyle = "rgba(40,180,250,0.75)"; ctx.fillRect(20,14,38,40);' });
  }
  cases.push(
    { name: "gradient/duplicate-stops-and-save", body: 'const g=ctx.createConicGradient(0,32,32);'
      + 'g.addColorStop(0,"red"); g.addColorStop(0.5,"red"); g.addColorStop(0.5,"blue");'
      + 'g.addColorStop(1,"blue"); ctx.fillStyle=g; ctx.save(); ctx.fillStyle="green";'
      + 'ctx.restore(); ctx.fillRect(8,8,48,48);' },
    { name: "gradient/stroke-and-mutation", body: 'const g=ctx.createRadialGradient(28,24,0,28,24,20);'
      + 'g.addColorStop(0.5,"red"); ctx.strokeStyle=g; ctx.lineWidth=4; ctx.strokeRect(12,9,32,30);'
      + 'g.addColorStop(0.5,"blue"); ctx.strokeRect(8,5,40,38);' },
    { name: "gradient/no-stops", body: 'ctx.fillStyle="orange"; ctx.fillRect(8,8,32,32);'
      + 'ctx.globalCompositeOperation="copy"; ctx.fillStyle=ctx.createLinearGradient(1,1,20,25);'
      + 'ctx.fillRect(12,12,33,33);' },
    { name: "gradient/radial-outside-cone", body: 'const g=ctx.createRadialGradient(18,20,3,48,20,3);'
      + 'g.addColorStop(0,"red"); g.addColorStop(1,"red"); ctx.fillStyle=g; ctx.fillRect(6,6,50,50);' },
    { name: "dash/closed-seam", body: 'ctx.lineDashOffset=2; ctx.lineWidth=6; ctx.lineJoin="miter";'
      + 'ctx.setLineDash([16,4]); ctx.strokeRect(16,12,22,26);' },
    { name: "dash/zero-off-at-join", body: 'ctx.lineDashOffset=2; ctx.lineWidth=6; ctx.lineJoin="miter";'
      + 'ctx.setLineDash([16,0]); ctx.beginPath(); ctx.moveTo(8,15); ctx.lineTo(22,15);'
      + 'ctx.lineTo(22,48); ctx.stroke();' },
    { name: "copy/fractional-clip", body: 'ctx.fillStyle="red"; ctx.fillRect(3,3,58,58);'
      + 'ctx.beginPath(); ctx.rect(10.25,9.25,43.5,44); ctx.clip();'
      + 'ctx.globalCompositeOperation="copy"; ctx.fillStyle="yellow"; ctx.fillRect(17,17,17,17);' },
    { name: "miter/nearly-parallel", body: 'ctx.lineWidth = 4; ctx.miterLimit = 1000; ctx.beginPath();'
      + 'ctx.moveTo(4, 30); ctx.lineTo(60, 31); ctx.lineTo(4, 32.5); ctx.stroke();' },
    { name: "miter/nearly-parallel-limited", body: 'ctx.lineWidth = 4; ctx.beginPath();'
      + 'ctx.moveTo(4, 30); ctx.lineTo(60, 31); ctx.lineTo(4, 32.5); ctx.stroke();' },
    { name: "curve/small-radius", body: 'ctx.lineWidth = 3; ctx.lineJoin = "round"; ctx.beginPath();'
      + 'ctx.moveTo(10, 40); ctx.arcTo(30, 10, 50, 40, 0.75); ctx.lineTo(50, 40); ctx.stroke();'
      + 'ctx.beginPath(); ctx.arc(20, 50, 0.6, 0, 2 * Math.PI); ctx.fill();' },
    { name: "fill/self-crossing-nonzero", body: 'ctx.beginPath(); ctx.moveTo(32, 4); ctx.lineTo(50, 58);'
      + 'ctx.lineTo(4, 22); ctx.lineTo(60, 22); ctx.lineTo(14, 58); ctx.closePath(); ctx.fill();' },
    { name: "fill/self-crossing-evenodd", body: 'ctx.beginPath(); ctx.moveTo(32, 4); ctx.lineTo(50, 58);'
      + 'ctx.lineTo(4, 22); ctx.lineTo(60, 22); ctx.lineTo(14, 58); ctx.closePath(); ctx.fill("evenodd");' },
    ...["round", "square", "butt"].map(cap => ({ name: "cap/zero-length-" + cap,
      body: 'ctx.lineWidth = 9; ctx.lineCap = "' + cap + '"; ctx.beginPath(); ctx.moveTo(20.5, 20.25);'
        + 'ctx.lineTo(20.5, 20.25); ctx.moveTo(44, 40); ctx.closePath(); ctx.stroke();' })),
    ...["round", "square"].map(cap => ({ name: "dash/zero-on-" + cap,
      body: 'ctx.lineWidth = 5; ctx.lineCap = "' + cap + '"; ctx.setLineDash([0, 9]); ctx.beginPath();'
        + 'ctx.moveTo(6, 10); ctx.lineTo(58, 38); ctx.stroke();' })),
    { name: "dash/closed-seam-at-zero", body: 'ctx.lineWidth=6; ctx.lineJoin="miter";'
      + 'ctx.setLineDash([200,4]); ctx.strokeRect(16,12,22,26);' },
    { name: "copy/dash-covers-nothing", body: 'ctx.fillStyle="#3080c0"; ctx.fillRect(0,0,64,64);'
      + 'ctx.globalCompositeOperation="copy"; ctx.setLineDash([0,6]); ctx.lineWidth=4;'
      + 'ctx.beginPath(); ctx.moveTo(4,30); ctx.lineTo(60,30); ctx.stroke();' },
    { name: "gradient/zero-length-linear", body: 'ctx.fillStyle="#30c060"; ctx.fillRect(0,0,64,64);'
      + 'const g=ctx.createLinearGradient(20,20,20,20); g.addColorStop(0,"red"); g.addColorStop(1,"blue");'
      + 'ctx.fillStyle=g; ctx.fillRect(8,8,40,40);' },
    ...[0.25, 0.6].map((alpha, i) => ({ name: "gradient/global-alpha-" + i,
      body: 'ctx.fillStyle="#2050a0"; ctx.fillRect(0,0,64,64); ctx.globalAlpha=' + alpha + ';'
        + 'const g=ctx.createLinearGradient(6,0,58,0); g.addColorStop(0,"rgba(255,200,0,0.75)");'
        + 'g.addColorStop(1,"#e02060"); ctx.fillStyle=g; ctx.fillRect(6,6,52,52);' })),
    { name: "coordinates/huge-finite", body: 'ctx.beginPath(); ctx.moveTo(-(2**80), -(2**80));'
      + 'ctx.lineTo(2**80, 2**80); ctx.lineTo(-(2**80), 2**80); ctx.closePath(); ctx.fill();' },
    { name: "coordinates/translated-stroke", body: 'ctx.lineWidth = 3; ctx.beginPath(); ctx.moveTo(10, 20);'
      + 'ctx.lineTo(50.25, 20.5); ctx.lineTo(30, 44); ctx.translate(2**28, 0); ctx.stroke();' },
    { name: "callbacks/style-then-draw", body: 'ctx.fillStyle = "#c03010"; ctx.lineWidth = 5; flush();'
      + 'ctx.fillRect(6, 6, 30, 30); flush(); ctx.beginPath(); ctx.moveTo(10, 50); ctx.lineTo(55, 40); ctx.stroke();' },
    { name: "callbacks/clip-path-and-gradient", body: 'ctx.save(); ctx.beginPath(); ctx.rect(8.5, 8, 40, 44);'
      + 'ctx.clip(); const g = ctx.createRadialGradient(28, 30, 2, 28, 30, 26); g.addColorStop(0, "white"); flush();'
      + 'g.addColorStop(1, "#108040"); ctx.fillStyle = g; ctx.beginPath(); ctx.moveTo(2, 2); flush();'
      + 'ctx.lineTo(60, 10); ctx.lineTo(30, 62); ctx.fill(); ctx.restore(); flush(); ctx.fillRect(40, 40, 20, 20);' },
    { name: "refusal/image", body: 'ctx.drawImage(tile, 8, 8, 30, 30);' },
    { name: "refusal/pattern", body: 'ctx.fillStyle=ctx.createPattern(tile, "repeat"); ctx.fillRect(8,8,30,30);' },
    { name: "refusal/shadow-color", body: 'ctx.shadowColor="red"; ctx.shadowOffsetX=3; ctx.fillRect(8,8,30,30);' },
    { name: "refusal/shadow-blur", body: 'ctx.shadowBlur=2; ctx.shadowColor="red"; ctx.fillRect(8,8,30,30);' },
    { name: "refusal/shadow-offset", body: 'ctx.shadowOffsetX=3; ctx.shadowColor="red"; ctx.fillRect(8,8,30,30);' },
  );
  return [...cases, ...past()];
}

/** Controls past the ranges. `whole` marks a program of integer rectangles
 * drawn source-over: no draw has a partial pixel, so its classes are those
 * per-draw isolation would give, and it is compared as a bitmap alone. */
function past() {
  const cases = [];
  const add = (name, body, whole = false) => cases.push({ name, body, whole });
  const rgba = (c, a) => 'rgba(' + c.join(",") + ',' + a + ')';
  // Fills layered 1, 2, 8 and 100 times at alpha bytes 1, 2, 127, 128 and
  // 254, in four colours, over four grounds, opaque and translucent.
  const alphas = [1, 2, 127, 128, 254];
  const colors = [[0, 0, 0], [255, 255, 255], [200, 90, 30], [20, 140, 250]];
  const grounds = [[100, 100, 100], [230, 40, 90], [10, 200, 60], [250, 250, 250]];
  for (const layers of [1, 2, 8, 100]) {
    for (const [kind, ga] of [["opaque", 1], ["translucent", 0.45]]) {
      let body = '';
      grounds.forEach((g, i) => { body += 'ctx.fillStyle = "' + rgba(g, ga) + '"; ctx.fillRect(' + 16 * i + ',0,16,64);'; });
      body += 'for (let n = 0; n < ' + layers + '; n++) {';
      alphas.forEach((a, j) => colors.forEach((c, i) => {
        body += 'ctx.fillStyle = "' + rgba(c, a / 255) + '"; ctx.fillRect(' + 16 * i + ',' + (2 + 12 * j) + ',16,12);';
      }));
      add("layers/" + layers + "/" + kind, body + '}', true);
    }
  }
  // The whole grid: every alpha byte (columns, a quarter a case), 64 grounds
  // (rows), a colour a column, layered 1, 2, 8 and 100 times.
  for (const layers of [1, 2, 8, 100]) {
    for (const kind of ["opaque", "translucent"]) {
      for (let q = 0; q < 4; q++) {
        let body = 'for (let y = 0; y < 64; y++) { ctx.fillStyle = "rgba(" + (y * 4 + 1) + "," + (255 - y * 4) + ","'
          + ' + (y * 71) % 256 + "," + ' + (kind === "opaque" ? '1' : '(y * 4 + 2) / 255') + ' + ")"; ctx.fillRect(0, y, 64, 1); }'
          + 'for (let n = 0; n < ' + layers + '; n++) for (let x = 0; x < 64; x++) {'
          + 'const a = x * 4 + ' + q + '; ctx.fillStyle = "rgba(" + (x * 53 + ' + 17 * q + ') % 256 + "," + (x * 101) % 256'
          + ' + "," + (255 - (x * 29) % 256) + "," + a / 255 + ")"; ctx.fillRect(x, 0, 1, 64); }';
        add("blend-grid/" + layers + "/" + kind + "/" + q, body, true);
      }
    }
  }
  // Global alpha with translucent colours and gradient stops.
  add("alpha/global-times-colour", 'ctx.fillStyle = "#30a0c0"; ctx.fillRect(0,0,64,64); ctx.globalAlpha = 0.3;'
    + 'ctx.fillStyle = "rgba(240,60,20,0.4)"; ctx.fillRect(6,6,30,30); ctx.globalAlpha = 0.71;'
    + 'ctx.fillStyle = "rgba(20,60,240,0.93)"; ctx.fillRect(20,20,38,38);');
  add("alpha/global-times-stop", 'ctx.fillStyle = "rgba(200,200,40,0.5)"; ctx.fillRect(0,0,64,64); ctx.save(); ctx.globalAlpha = 0.55;'
    + 'const g = ctx.createLinearGradient(4,0,60,0); g.addColorStop(0,"rgba(255,0,0,0.6)"); g.addColorStop(1,"rgba(0,0,255,0.2)");'
    + 'ctx.fillStyle = g; ctx.fillRect(4,4,56,56); ctx.restore(); ctx.fillStyle = "rgba(0,0,0,0.5)"; ctx.fillRect(24,24,16,16);');
  // Gradients whose centre or line passes through pixel centres, with
  // coincident and unordered stops, at lengths from 0.01 to 1e20 pixels.
  const ramp = 'g.addColorStop(0,"red"); g.addColorStop(1,"blue");';
  [
    ['radial-start-at-centre', 'createRadialGradient(10.5,10.5,5,10.5,10.5,20)', ramp],
    ['radial-zero-at-centre', 'createRadialGradient(20.5,20.5,0,20.5,20.5,15)', ramp],
    ['radial-equal-circles', 'createRadialGradient(31.5,31.5,10,31.5,31.5,10)', ramp],
    ['conic-at-centre', 'createConicGradient(0,31.5,31.5)', ramp],
    ['linear-through-centres', 'createLinearGradient(10.5,20.5,40.5,20.5)', ramp],
    ['coincident-stops', 'createLinearGradient(8,0,56,0)',
      'g.addColorStop(0.5,"red"); g.addColorStop(0.5,"lime"); g.addColorStop(0.5,"blue"); g.addColorStop(1,"black");'],
    ['unordered-stops', 'createLinearGradient(8,0,56,0)',
      'g.addColorStop(0.8,"red"); g.addColorStop(0.2,"lime"); g.addColorStop(0.5,"blue");'],
    ['length-hundredth', 'createLinearGradient(30,0,30.01,0)', ramp],
    ['length-half', 'createLinearGradient(30,0,30.5,0)', ramp],
    ['length-thousand', 'createLinearGradient(-500,0,500,0)', ramp],
    ['length-1e20', 'createLinearGradient(-1e20,0,1e20,0)', ramp],
    ['radial-length-1e20', 'createRadialGradient(32,32,0,32,32,1e20)', ramp],
  ].forEach(([name, make, stops]) => add("gradient-past/" + name,
    'const g = ctx.' + make + ';' + stops + 'ctx.fillStyle = g; ctx.fillRect(2,2,60,60);'));
  // Blurs of 0, 0.5, 1, 2, 3 and 100; offset only; under a clip, a scale and
  // a rotation; with a transparent shadow colour.
  [0, 0.5, 1, 2, 3, 100].forEach(blur => add("blur-past/" + blur, 'ctx.shadowColor = "#203080"; ctx.shadowBlur = ' + blur
    + '; ctx.shadowOffsetX = 3; ctx.shadowOffsetY = 2; ctx.fillStyle = "#30a050"; ctx.fillRect(14,12,24,22);'));
  add("blur-past/offset-only", 'ctx.shadowColor = "rgba(120,20,160,0.7)"; ctx.shadowOffsetX = -5; ctx.shadowOffsetY = 7;'
    + 'ctx.fillStyle = "#e08020"; ctx.beginPath(); ctx.arc(32,28,14,0,2*Math.PI); ctx.fill();');
  add("blur-past/clipped", 'ctx.beginPath(); ctx.rect(4,4,44,40); ctx.clip(); ctx.shadowColor = "black"; ctx.shadowBlur = 4;'
    + 'ctx.shadowOffsetX = 4; ctx.shadowOffsetY = 4; ctx.fillStyle = "#3070e0"; ctx.fillRect(16,14,30,24);');
  add("blur-past/scaled", 'ctx.scale(1.5,0.8); ctx.shadowColor = "black"; ctx.shadowBlur = 3; ctx.shadowOffsetX = 4;'
    + 'ctx.fillStyle = "#e03070"; ctx.fillRect(8,14,24,40);');
  add("blur-past/rotated", 'ctx.translate(32,32); ctx.rotate(0.45); ctx.shadowColor = "#105030"; ctx.shadowBlur = 5;'
    + 'ctx.shadowOffsetY = 3; ctx.fillStyle = "#f0d040"; ctx.fillRect(-14,-10,28,20);');
  // A small blur's halo beside an opaque shape with fractional edges.
  [1, 1.5, 2].forEach(blur => add("blur-past/halo-" + blur, 'ctx.shadowColor = "black"; ctx.shadowBlur = ' + blur
    + '; ctx.fillStyle = "#30a050"; ctx.fillRect(10.5,12.25,30.5,24.5);'));
  add("blur-past/transparent-colour", 'ctx.shadowColor = "rgba(255,0,0,0)"; ctx.shadowBlur = 6; ctx.shadowOffsetX = 5;'
    + 'ctx.fillStyle = "#4080c0"; ctx.fillRect(12,12,30,30);');
  // Images: source rectangles partly and wholly outside, negative and zero
  // sizes, smoothing on and off at non-integer scales, a coloured smoothed
  // crop and one smoothed texel.
  const ground = 'ctx.fillStyle = "#d8e0f0"; ctx.fillRect(0,0,64,64);';
  const sharp = 'ctx.imageSmoothingEnabled = false;';
  [
    ['partly-outside', 'ctx.drawImage(photo, -1, 1, 3, 2, 6, 6, 30, 20);'],
    ['partly-outside-sharp', sharp + 'ctx.drawImage(photo, 2, -1, 3, 4, 6, 6, 45, 40);'],
    ['wholly-outside', 'ctx.drawImage(photo, 5, 5, 2, 2, 6, 6, 20, 20);'],
    ['negative-sizes', 'ctx.drawImage(photo, 3, 3, -2, -2, 40, 40, -30, -25);'],
    ['zero-size', 'ctx.drawImage(photo, 0, 0, 0, 2, 6, 6, 20, 20); ctx.drawImage(photo, 6, 6, 0, 20);'],
    ['smooth-fractional', 'ctx.drawImage(photo, 5.25, 6.5, 37.3, 29.7);'],
    ['sharp-fractional', sharp + 'ctx.drawImage(photo, 5.25, 6.5, 37.3, 29.7);'],
    ['smooth-crop', 'ctx.drawImage(photo, 1, 1, 2, 2, 8, 8, 48, 48);'],
    ['smooth-texel', 'ctx.drawImage(photo, 1, 0, 1, 1, 10, 10, 40, 40);'],
  ].forEach(([name, draw]) => add("image-past/" + name, ground + draw));
  // Patterns across several tiles in each repetition, under a pattern matrix
  // and an author matrix that do not commute, smoothed and not.
  for (const rep of ["repeat", "repeat-x", "repeat-y", "no-repeat"]) {
    for (const smooth of [false, true]) {
      add("pattern-past/" + rep + (smooth ? "/smooth" : "/sharp"), ground + (smooth ? '' : sharp)
        + 'const p = ctx.createPattern(photo, "' + rep + '"); p.setTransform({a:2,b:0.5,c:-0.3,d:1.5,e:3,f:2});'
        + 'ctx.translate(10,8); ctx.rotate(0.3); ctx.scale(1.2,0.9); ctx.fillStyle = p; ctx.fillRect(-12,-12,70,70);');
    }
  }
  // putImageData with dirty rectangles at negative offsets and off the canvas.
  const data = 'const d = ctx.createImageData(24, 20); for (let i = 0; i < 480; i++) {'
    + 'd.data[4*i] = (i * 37) % 256; d.data[4*i+1] = (i * 11) % 256; d.data[4*i+2] = 255 - i % 256;'
    + 'd.data[4*i+3] = [0, 1, 128, 254, 255][i % 5]; }';
  [
    ['negative-offset-dirty', 'ctx.putImageData(d, -5, -4, 2, 3, 10, 8);'],
    ['negative-dirty', 'ctx.putImageData(d, 10, 10, -3, -2, 8, 7);'],
    ['off-canvas', 'ctx.putImageData(d, 70, 10); ctx.putImageData(d, 10, -30);'],
    ['mostly-off', 'ctx.putImageData(d, 55, 58);'],
  ].forEach(([name, put]) => add("put-past/" + name, 'ctx.fillStyle = "#406080"; ctx.fillRect(4,4,50,50);' + data + put));
  // For the seeded painters: a put whose alpha rises one step in sixteen
  // across 24 columns, over transparent ground, so a put one column off
  // moves no pixel by more than its neighbour's alpha; a source of two
  // opaque colours, so a wrong filter leaves coverage unchanged; and
  // translucent unblurred shadows with fractional edges.
  add("put-past/ramp-over-transparent", 'const d = ctx.createImageData(24, 20); for (let i = 0; i < 480; i++) {'
    + 'd.data[4*i] = 30; d.data[4*i+1] = 90; d.data[4*i+2] = 200; d.data[4*i+3] = 1 + Math.floor(15 * (i % 24) / 23); }'
    + 'ctx.putImageData(d, 10, 12);');
  [
    ['smooth', 'ctx.drawImage(pair, 8, 8, 30, 30);'],
    ['smooth-fractional', 'ctx.drawImage(pair, 6.5, 7.25, 41, 37);'],
    ['smooth-rotated', 'ctx.translate(32,32); ctx.rotate(0.3); ctx.drawImage(pair, -18, -16, 36, 32);'],
    ['sharp-fractional', sharp + 'ctx.drawImage(pair, 6.5, 7.25, 41, 37);'],
  ].forEach(([name, draw]) => add("image-pair/" + name, ground + draw));
  add("shadow-past/translucent-half", 'ctx.shadowColor = "rgba(200,30,30,0.5)"; ctx.shadowOffsetX = -3.5; ctx.shadowOffsetY = 2;'
    + 'ctx.fillStyle = "#30a050"; ctx.fillRect(14,12,30,24);');
  add("shadow-past/translucent-alpha", 'ctx.globalAlpha = 0.6; ctx.shadowColor = "#203080"; ctx.shadowOffsetX = 2.5;'
    + 'ctx.shadowOffsetY = 3.5; ctx.fillStyle = "#e0a030"; ctx.fillRect(10,10,30,24);');
  // Each drawn operator: a self-overlapping translucent path over a
  // translucent destination; under a clip with fractional edges; with a
  // pattern source; and stroking an empty outline.
  const destination = 'ctx.fillStyle = "rgba(30,90,220,0.55)"; ctx.fillRect(4,6,40,44); ctx.fillStyle = "#208040"; ctx.fillRect(30,4,30,24);';
  for (const op of ["destination-out", "copy", "source-atop", "destination-over", "lighter", "xor", "screen",
    "source-in", "source-out", "destination-in", "destination-atop"]) {
    const set = 'ctx.globalCompositeOperation = "' + op + '";';
    add("operator-past/" + op + "/self-overlapping", destination + set + 'ctx.fillStyle = "rgba(250,140,20,0.7)";'
      + 'ctx.beginPath(); ctx.moveTo(32,3); ctx.lineTo(52,58); ctx.lineTo(4,22); ctx.lineTo(60,22); ctx.lineTo(12,58);'
      + 'ctx.closePath(); ctx.fill();');
    add("operator-past/" + op + "/fractional-clip", destination + 'ctx.beginPath(); ctx.rect(10.25,9.5,40.5,41.25); ctx.clip();'
      + set + 'ctx.fillStyle = "rgba(250,140,20,0.7)"; ctx.fillRect(18,16,40,40);');
    add("operator-past/" + op + "/pattern", destination + sharp + set + 'ctx.fillStyle = ctx.createPattern(photo, "repeat");'
      + 'ctx.fillRect(14.5,12,36,40);');
    add("operator-past/" + op + "/empty-outline", destination + set + 'ctx.setLineDash([0,6]); ctx.lineWidth = 4;'
      + 'ctx.beginPath(); ctx.moveTo(4,30); ctx.lineTo(60,30); ctx.stroke();');
  }
  return [...cases, ...modes()];
}

/** The operators that read the destination's colour (Compositing and Blending
 * Level 1), each a family of controls: every pair of eight colours, chosen so
 * each branch of each formula is reached (channels 0 and 255, either side of
 * one half and one quarter, darker and lighter, low and high saturation and
 * luminosity), opaque and translucent source over opaque and translucent
 * ground; an antialiased shape; a self-overlapping path; a clip with
 * fractional edges; global alpha; a gradient and a pattern source. */
export const MODES = ["multiply", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light",
  "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity"];
function modes() {
  const cases = [];
  const add = (name, body, whole = false) => cases.push({ name, body, whole });
  const colors = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 128, 255], [230, 200, 30], [40, 100, 60],
    [128, 128, 128], [191, 51, 102]];
  const rgba = (c, a) => 'rgba(' + c.join(",") + ',' + a + ')';
  // Grounds in rows, sources in columns, eight pixels each.
  const grounds = a => colors.map((c, i) => 'ctx.fillStyle = "' + rgba(c, a) + '"; ctx.fillRect(0,' + 8 * i + ',64,8);').join('');
  const sources = a => colors.map((c, i) => 'ctx.fillStyle = "' + rgba(c, a) + '"; ctx.fillRect(' + 8 * i + ',0,8,64);').join('');
  const sharp = 'ctx.imageSmoothingEnabled = false;';
  for (const op of MODES) {
    const set = 'ctx.globalCompositeOperation = "' + op + '";';
    for (const [s, sa] of [["opaque", 1], ["translucent", 0.6]]) {
      for (const [g, ga] of [["opaque", 1], ["translucent", 0.7]]) {
        add("mode/" + op + "/" + s + "-over-" + g, grounds(ga) + set + sources(sa), true);
      }
    }
    add("mode/" + op + "/global-alpha", grounds(1) + set + 'ctx.globalAlpha = 0.55;' + sources(1), true);
    add("mode/" + op + "/shape", grounds(1) + 'ctx.clearRect(32,0,32,64);' + grounds(0.5).replaceAll('fillRect(0,', 'fillRect(32,').replaceAll(',64,8)', ',32,8)')
      + set + 'ctx.fillStyle = "rgba(240,150,40,0.8)"; ctx.fillRect(6.5,8.25,33.25,40.5);'
      + 'ctx.fillStyle = "#3070d0"; ctx.translate(32,32); ctx.rotate(0.5); ctx.fillRect(-26.5,-6.25,53,12.5);');
    add("mode/" + op + "/self-overlapping", grounds(0.8) + set + 'ctx.fillStyle = "rgba(250,140,20,0.7)";'
      + 'ctx.beginPath(); ctx.moveTo(32,3); ctx.lineTo(52,58); ctx.lineTo(4,22); ctx.lineTo(60,22); ctx.lineTo(12,58);'
      + 'ctx.closePath(); ctx.fill();');
    add("mode/" + op + "/fractional-clip", grounds(1) + 'ctx.beginPath(); ctx.rect(10.25,9.5,40.5,41.25); ctx.clip();'
      + set + sources(0.85));
    add("mode/" + op + "/gradient", grounds(0.9) + set + 'const g = ctx.createLinearGradient(2,0,62,40);'
      + 'g.addColorStop(0,"#f0e020"); g.addColorStop(0.5,"rgba(20,200,220,0.9)"); g.addColorStop(1,"rgba(96,16,160,0.6)");'
      + 'ctx.fillStyle = g; ctx.fillRect(0,0,64,64);', true);
    add("mode/" + op + "/pattern", grounds(1) + sharp + set + 'ctx.fillStyle = ctx.createPattern(photo, "repeat");'
      + 'ctx.fillRect(14.5,12,36,40);');
  }
  // Near greys, whose channels differ by one, over saturated grounds: the
  // non-separable operators take the source's hue from its unrounded colour.
  const saturated = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255], [255, 0, 255], [127, 254, 1],
    [200, 100, 50]];
  const greys = [[103, 102, 102], [102, 103, 102], [102, 102, 103], [127, 128, 128], [128, 127, 127], [1, 0, 1],
    [254, 255, 254], [60, 61, 60]];
  for (const op of MODES.slice(10)) {
    add("mode/" + op + "/near-grey", saturated.map((c, i) => 'ctx.fillStyle = "' + rgba(c, 1) + '"; ctx.fillRect(0,' + 8 * i + ',64,8);').join('')
      + 'ctx.globalCompositeOperation = "' + op + '";'
      + greys.map((c, i) => 'ctx.fillStyle = "' + rgba(c, 0.8) + '"; ctx.fillRect(' + 8 * i + ',0,8,64);').join(''), true);
  }
  return cases;
}

export function programs(thin) {
  return thin ? seeds.slice(0, 1) : [...seeds, ...generated(), ...sharedCases()];
}

export const SEEDS = seeds.length;
