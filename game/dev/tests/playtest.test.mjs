import { describe, expect, test } from 'bun:test';
import { subscribe } from '../page.mjs';
import { tune } from '../serve.mjs';
import { buildRequest, parsePlaytestArgs, runBinRequests, runLiveRequest } from '../playtest.mjs';

describe('playtest CLI & live dev-host hook (LLP 1183.027)', () => {
  test('parses CLI verbs and enforces live capability matrix', async () => {
    expect(buildRequest(['pause'])).toEqual({ op: 'clock', mode: 'held' });
    expect(buildRequest(['resume'])).toEqual({ op: 'clock', mode: 'live' });
    expect(buildRequest(['step', '12'])).toEqual({ op: 'step', ticks: 12 });
    expect(buildRequest(['input', 'tap', 'jump', '2'])).toEqual({
      op: 'input',
      kind: 'tap',
      action: 'jump',
      hold_ticks: 2,
    });
    expect(buildRequest(['input', 'reset-input', '1'])).toEqual({
      op: 'input',
      kind: 'reset_input',
      player: 1,
    });
    expect(buildRequest(['input', 'reset_input'])).toEqual({
      op: 'input',
      kind: 'reset_input',
    });
    expect(buildRequest(['input', 'drag', '{"from":[10,20],"to":[50,60],"steps":3}'])).toEqual({
      op: 'input',
      kind: 'drag',
      from: [10, 20],
      to: [50, 60],
      steps: 3,
    });
    expect(buildRequest(['input', 'flick', '{"from":[0,0],"velocity_px_s":[600,0],"duration_ms":100}'])).toEqual({
      op: 'input',
      kind: 'flick',
      from: [0, 0],
      velocity_px_s: [600, 0],
      duration_ms: 100,
    });
    expect(buildRequest(['input', 'detent-drag', '{"from":[50,0],"to":[50,300],"steps":4,"hold_ticks":2}'])).toEqual({
      op: 'input',
      kind: 'detent_drag',
      from: [50, 0],
      to: [50, 300],
      steps: 4,
      hold_ticks: 2,
    });
    expect(parsePlaytestArgs(['--bin', 'game', '--gesture-id', 'lp-1', 'input', 'longpress', '{"at":[40,40],"hold_ticks":12}']).request).toEqual({
      op: 'input',
      kind: 'longpress',
      at: [40, 40],
      hold_ticks: 12,
      gesture_id: 'lp-1',
    });
    expect(parsePlaytestArgs(['--bin', 'game', '--gesture-id', 'g-1', 'input', 'press', 'jump', '0']).request).toEqual({
      op: 'input',
      kind: 'press',
      action: 'jump',
      player: 0,
      gesture_id: 'g-1',
    });
    expect(parsePlaytestArgs(['--url', 'http://127.0.0.1:8000', '--token', 't', 'observe', 'state,facts'])).toMatchObject({
      mode: 'url',
      token: 't',
      request: { op: 'observe', mask: ['state', 'facts'] },
    });

    const refused = await runLiveRequest({
      url: 'http://127.0.0.1:8000',
      token: 't',
      request: { op: 'export_drive' },
    });
    expect(refused.status).toBe(400);
    expect(refused.json.ok).toBe(false);
    expect(refused.json.refused).toBe('unsupported_in_live_mode');
    expect(refused.json.phase).toBe('validate');
    expect(refused.json.may_have_applied).toBe(false);
  });

  test('serve.mjs /tune/playtest requires X-Tune-Token (auth enforced)', async () => {
    const handler = tune({ revision: 0, describe: () => ({}) }, {
      token: 'secret-tok',
      origin: 'http://127.0.0.1:8000',
      playtest: body => ({ ok: true, tick: '5', data: { got: body.op } }),
    });
    const noTok = await handler(new Request('http://127.0.0.1:8000/tune/playtest', {
      method: 'POST',
      headers: { Origin: 'http://127.0.0.1:8000', 'Content-Type': 'application/json' },
      body: JSON.stringify({ op: 'step', ticks: 1 }),
    }));
    expect(noTok.status).toBe(403);

    const withTok = await handler(new Request('http://127.0.0.1:8000/tune/playtest', {
      method: 'POST',
      headers: {
        Origin: 'http://127.0.0.1:8000',
        'X-Tune-Token': 'secret-tok',
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({ op: 'step', ticks: 1 }),
    }));
    expect(withTok.status).toBe(200);
    expect(await withTok.json()).toEqual({ ok: true, tick: '5', data: { got: 'step' } });
  });

  test('page.mjs playtest listener freezes clock, steps, checkpoints, and restores sequentially', async () => {
    let tick = 0;
    let clockMode = 'live';
    const listeners = new Map();
    const answers = [];
    const game = {
      development: async () => ({ ok: true, tick: String(tick) }),
      clock: async mode => { clockMode = mode; },
      advance: async n => { tick += n; },
      draw: async () => {},
      state: async () => ({ tick, clockMode }),
      save: async () => new Uint8Array([tick]),
      load: async bytes => { tick = bytes[0]; },
    };
    const win = { game, addEventListener: () => {} };
    const source = {
      addEventListener: (ev, fn) => listeners.set(ev, fn),
      close: () => {},
    };
    await subscribe(win, () => source, () => {}, async body => { answers.push(body); });

    const fire = (id, request) => listeners.get('playtest')({
      data: JSON.stringify({ id, request }),
    });
    fire('1', { op: 'clock', mode: 'held' });
    fire('2', { op: 'step', ticks: 4 });
    fire('3', { op: 'checkpoint', name: 'cp1' });
    fire('4', { op: 'step', ticks: 10 });
    fire('5', { op: 'restore', name: 'cp1' });
    fire('6', { op: 'export_drive' });

    await new Promise(r => setTimeout(r, 30));
    expect(answers.map(a => [a.id, a.ok, a.tick])).toEqual([
      ['1', true, '0'],
      ['2', true, '4'],
      ['3', true, '4'],
      ['4', true, '14'],
      ['5', true, '4'],
      ['6', false, undefined],
    ]);
    expect(clockMode).toBe('held');
    expect(answers[5].message).toContain('unsupported_in_live_mode');
  });

  test('runBinRequests streams persistent JSONL batch over stdio', async () => {
    const script = "const t=await new Response(Bun.stdin.stream()).text();for(const l of t.trim().split('\\n'))if(l)console.log(JSON.stringify({ok:true,op:JSON.parse(l).op}));";
    const res = await runBinRequests({
      bin: [process.execPath, '-e', script],
      requests: [{ op: 'observe' }, { op: 'step', ticks: 5 }],
    });
    expect(res.code).toBe(0);
    expect(res.lines).toEqual([
      { ok: true, op: 'observe' },
      { ok: true, op: 'step' },
    ]);
  });
});
