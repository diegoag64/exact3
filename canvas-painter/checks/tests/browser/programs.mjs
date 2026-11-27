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
  for (const op of COMPOSITE.filter(op => !["copy", "source-over", "destination-out"].includes(op))) {
    cases.push({ name: "composite/" + op,
      body: 'ctx.fillRect(5,5,30,30); ctx.fillStyle="orange"; ctx.globalCompositeOperation='
        + JSON.stringify(op) + '; ctx.fillRect(20,20,30,30);' });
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
  return cases;
}

export function programs(thin) {
  return thin ? seeds.slice(0, 1) : [...seeds, ...generated(), ...sharedCases()];
}

export const SEEDS = seeds.length;
