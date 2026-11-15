import {test, expect} from 'bun:test';
import {routePayload} from './routes-browser.mjs';
import {compareNaive, variants} from './routes-hostless.mjs';

test('routes carrier mistakes are refused at engine coordinates', async () => {
  const product = await routePayload('witnesses');
  const failures = [];
  for (const [variant, coordinate] of Object.entries(variants)) {
    const p = product.find(p => p.name === coordinate);
    expect(p, coordinate).toBeDefined();
    compareNaive(p, '', p.observe);
    try { compareNaive(p, variant, p.observe); failures.push(variant); }
    catch (error) { console.info(`refused ${variant}: ${coordinate}: ${error.message.split('\n')[0]}`); }
  }
  expect(failures).toEqual([]);
}, 60000);
