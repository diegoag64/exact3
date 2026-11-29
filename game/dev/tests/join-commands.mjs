import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { call, frames } from '../../web/tests/browser.mjs';
import { picture } from './join-delivery.mjs';

/** Commands meet the real world and canvas, then leave the look editor's state untouched. */
export async function commandMeeting({ panel, garden, session, file, changed }) {
  const revision = session.revision, changes = structuredClone(session.changes), text = await readFile(file);
  const press = async (name, accepted = true) => {
    const response = panel.waitForResponse(r => r.url().endsWith('/tune/command'));
    await panel.getByRole('button', { name, exact: true }).click();
    const answer = await (await response).json();
    assert.equal(answer.ok, accepted, `command ${name}: ${answer.message}`);
    if (accepted) {
      assert.match(answer.tick, /^\d+$/, 'the command answers its admitted tick');
      await call(garden, 'advance', 1); await call(garden, 'draw', 1); await frames(garden, 2);
      await panel.locator('section').filter({ has: panel.getByRole('button', { name, exact: true }) }).locator('.note').filter({ hasText: `Admitted at tick ${answer.tick}` }).waitFor();
    }
    return answer;
  };
  const hour = panel.getByRole('spinbutton', { name: 'hour, clock, SetHour command', exact: true });
  assert.equal(await hour.count(), 1, 'the declared hour generates a hinted field');
  const count = panel.getByRole('spinbutton', { name: '0, garden, DevFill command', exact: true });
  assert.equal(await count.count(), 1, 'the positional command generates a count control');
  const empty = await garden.evaluate(() => window.published.status.census.plants);
  assert.equal(empty, 0, 'the actual garden starts empty');
  await count.fill('4'); await press('DevFill');
  assert.equal(await garden.evaluate(() => window.published.status.census.plants), 4, 'the counted command fills four actual garden cells');
  const before = await picture(garden);
  await hour.fill('18'); await press('SetHour');
  const dusk = await picture(garden), clock = await garden.evaluate(() => window.published.clock);
  assert(clock.day >= 500 && clock.day < 510, 'the command sets dusk in the world');
  assert(!dusk.png.equals(before.png), 'the answered hour changes canvas pixels');
  await panel.getByRole('combobox', { name: 'sky, SetWeather command', exact: true }).selectOption('Storm');
  await press('SetWeather');
  const storm = await picture(garden);
  assert.equal(await garden.evaluate(() => window.published.timers.sky.name), 'Storm', 'the command sets storm in the world');
  assert(!storm.png.equals(dusk.png), 'the answered weather changes canvas pixels');
  await press('GrowAll');
  const grown = await picture(garden), status = await garden.evaluate(() => window.published.status);
  assert.equal(status.census.plants, status.size * status.size, 'the command fills the world garden');
  assert(status.census.ripe > 0, 'the command grows ripe fruit');
  assert(!grown.png.equals(storm.png), 'the answered growth changes canvas pixels');
  let sent = 0;
  const commandURL = '**/tune/command';
  const countRequest = request => { if (request.url().endsWith('/tune/command')) sent++; };
  panel.on('request', countRequest);
  await panel.route(commandURL, async route => { await route.fetch(); await route.abort(); });
  await panel.getByRole('button', { name: 'SetWeather', exact: true }).click();
  const weather = panel.locator('section').filter({ has: panel.getByRole('button', { name: 'SetWeather', exact: true }) });
  await weather.locator('.note').filter({ hasText: 'may already be queued' }).waitFor();
  await panel.unroute(commandURL);
  const described = panel.waitForResponse(r => r.url().endsWith('/tune/describe'));
  await panel.getByRole('button', { name: 'Ask again', exact: true }).click();
  await described;
  assert.equal(await weather.getByRole('button', { name: 'SetWeather', exact: true }).isDisabled(), false, 'a lost answer leaves its command usable');
  assert.equal(sent, 1, 'reconnection does not send the uncertain command again');
  await press('SetWeather');
  assert.equal(sent, 2, 'a second explicit press sends once');
  panel.off('request', countRequest);
  const save = await call(garden, 'save');
  await hour.fill('24');
  const refusal = await press('SetHour', false);
  assert.match(refusal.message, /extent/, 'the checker names the command extent');
  assert.deepEqual((await call(garden, 'save')).bytes, save.bytes, 'a refused command queues nothing');
  assert.equal(session.revision, revision, 'commands change no revision');
  assert.deepEqual(session.changes, changes, 'commands enter no changed row');
  assert.deepEqual((await session.save()).saved, [], 'Save writes no command file');
  assert.deepEqual(await readFile(file), text, 'Save writes no command into look text');
  const beforeSlider = await picture(garden);
  const slider = panel.getByRole('slider', { name: 'fog_density slider, air, Daylight storm', exact: true });
  await slider.scrollIntoViewIfNeeded();
  const box = await slider.boundingBox();
  await changed(slider, async () => {
    await panel.mouse.move(box.x + box.width * 0.25, box.y + box.height / 2);
    await panel.mouse.down();
    await panel.mouse.move(box.x + box.width * 0.9, box.y + box.height / 2);
    await panel.mouse.up();
  });
  assert(!(await picture(garden)).png.equals(beforeSlider.png), 'the storm slider changes storm pixels');
}
