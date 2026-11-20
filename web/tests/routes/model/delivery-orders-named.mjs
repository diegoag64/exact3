import {abc, action, arrive, back, cache, clock, drain, fragment, history, quiet, reject, reload,
  row, scalarBack, toolbar} from './delivery-orders-schedules.mjs';

const ab = history('a', 'b');
const xy = history('x', 'y');
const edit = action('edit7');
const correction = [...abc, back, toolbar(-2)];
const refusal = phase => reject(phase, 'AbortError');
const corrected = (...events) => [...abc, back, back, ...events, arrive()];
const named = (name, events, fixture) => row(name, [...events, quiet], fixture);

export const namedOrders = [
  named('committed rejects before late arrival', [...abc, back, refusal('committed'), arrive(), drain]),
  named('finished rejects before late arrival', [...abc, back, refusal('finished'), arrive(), drain]),
  named('definite rejection before late arrival', [...abc, back, reject('committed', 'InvalidStateError'), arrive()]),
  named('rejection with no late arrival', [...abc, back, refusal('committed')]),
  named('rejected Back with a preexisting Forward entry', [...abc, toolbar(-1), back, refusal('committed'), arrive(), drain, toolbar(1)]),
  named('Firefox rejection then two arrivals', [...ab, back, ['announce-traversal', 0],
    refusal('committed'), refusal('finished'), ['announce-toolbar', -2], arrive(), ['toolbar', -2, 'entry-only'], drain]),
  named('late folded Back', [...abc, back, back, clock(1001), arrive(), drain]),
  named('single late Back', [...abc, back, clock(1001), arrive()]),
  named('late arrival after accepted push', [...abc, back, ...history('x'), clock(1001), arrive()]),
  named('first push after deadline', [...abc, back, clock(1001), ...history('x'), arrive()]),
  named('first edit after deadline', [...ab, scalarBack, clock(1001), edit, arrive(), reload], 'order-scalar'),
  named('silent push then reload', [...abc, back, ...history('x'), ['silent'], clock(1001), reload]),
  named('silent push edit then reload', [...ab, scalarBack, ...history('x'), edit, ['silent'], clock(1001), reload], 'order-scalar'),
  named('silent edit then reload', [...ab, scalarBack, edit, ['silent'], clock(1001), reload], 'order-scalar'),
  named('root edit survives a late receipt and Back', [...ab, scalarBack, edit, arrive(), toolbar(-1)], 'order-scalar'),
  named('own edit survives Forward', [...history('a'), action('own-edit7'), toolbar(-1), toolbar(1)], 'order-own'),
  named('own edit beneath the top survives reload', [...history('a'), action('own-edit7'), ...history('b'),
    action('own-edit8'), reload, toolbar(-1)], 'order-own'),
  named('held tab then two pushes, refused', [...abc, back, action('other'), ...xy, refusal('committed')]),
  named('held replace of arrival then push', [...abc, back, action('replace-r'), ...history('y'), arrive()]),
  named('held replace between two pushes', [...abc, back, ...history('x'), action('replace-r'), ...history('y'), arrive()]),
  named('held fragment then push with draft', [...ab, scalarBack, edit, fragment, ...history('y'), arrive(), reload,
    toolbar(-1), toolbar(-1), reload], 'order-scalar'),
  named('held pushes with folded shortening', [...abc, back, ...xy, back, ...history('z'), arrive(), drain]),
  named('held no-op push to desired URL', [...abc, back, ...history('b'), arrive()]),
  named('held push to an earlier URL as a new visit', [...abc, back, ...history('x', 'b'), arrive()]),
  named('two held pushes and refusal', [...abc, back, ...xy, refusal('committed'), toolbar(-1)]),
  named('two held pushes with late arrival', [...abc, back, ...xy, arrive()]),
  named('old receipt keeps the newer folded Back', [...abc, back, ...history('x'), action('go-a'), back,
    arrive(), arrive(1), drain]),
  named('corrective push bypasses authored navigate', [...abc, back, ...history('x'), arrive()], 'order-presentation'),
  named('focus capture after a refused Back avoids its source entry', [...abc, ['focus-control', 'edit1'], back,
    refusal('committed'), ['focus-control', 'edit2'], ...history('x')], 'order-presentation'),
  named('receipt before the next frame carries the heading landing', [...ab, back, ...history('x'), arrive(),
    ['frames']], 'order-presentation'),
  named('Back returns to a kept edit on a discarded entry', [...ab, scalarBack, ...history('x'), edit,
    ...history('y'), arrive(), action('go-x'), ['kept-value', 7]], 'order-scalar'),
  named('Firefox push stalls original delivery', [['carrier', 'firefox'], ...abc, back, ...xy, arrive(), toolbar(-1)]),
  ...['throw', 'missing', 'committed', 'finished'].map(kind => {
    const synchronous = kind === 'throw' || kind === 'missing';
    return named('correction ' + kind, synchronous ? corrected(['refuse-traversal', kind])
      : [...corrected(), reject(kind, 'AbortError', 1)]);
  }),
  named('old arrival interrupts newer authored Back', [...correction, back, arrive(), reject('committed', 'AbortError', 1)]),
  named('older rejection leaves a newer hold', [...abc, back, refusal('finished'), back, arrive(), drain]),
  named('cache first then entry change', [...abc, back, ...history('x'), arrive(0, 'cache-first'), ['repeat']]),
  named('entry change then cache with newer request', [...abc, back, back, arrive(), cache, drain]),
  named('promise before entry change', [...abc, back, ...history('x'), arrive(0, 'promise-first'), ['repeat']]),
  named('promise only after held push', [...abc, back, ...history('x'), arrive(0, 'promise-first')]),
  named('finished fulfilment alone', [...abc, back, ...history('x'), ['promise', 0, 'finished']]),
  named('late key revisited from toolbar before expiry', [...abc, back, refusal('committed'), toolbar(-1), drain]),
  named('late key revisited from toolbar after expiry', [...abc, back, refusal('committed'), clock(60_000), toolbar(-1), drain]),
  named('two toolbar Backs onto expected key', [...abc, action('back-twice'), toolbar(-1), toolbar(-1), drain]),
  named('disposed correction target', [...abc, back, toolbar(-2), ...history('r'), arrive()]),
  named('correction target disposed after submission', [...abc, ...history('y'), action('go-a'),
    toolbar(-1), arrive(), ['external-push','/r'], drain]),
  named('correction arrives at its own key', [...correction, arrive(), arrive(1), drain]),
  named('second toolbar interrupts a correction', [...correction, arrive(), toolbar(1), arrive(1), drain]),
  named('initial traversal throws', [...abc, ['refuse-traversal', 'throw'], back]),
  named('initial traversal has no committed', [...abc, ['refuse-traversal', 'missing'], back]),
  named('intermediate settlement push throws', [...abc, back, ...xy, ['push-fault', 1], arrive()]),
  {...named('redirect push/1/0/arrival', [...abc, action('back-push'), clock(1000), ...history('y'), arrive()],
    'order-redirect'), redirect:'push'},
  named('nested publication from push listener', [...ab, ['nested-push', 'push-y'], ...history('x')]),
  named('ordinary navigation uses the browser entry', [...ab, fragment, action('replace-r'), reload, toolbar(-1), toolbar(1)]),
  named('native fragment change while Back is held', [...ab, back, ['link','/b#details'], arrive(), drain]),
  named('focus changed before held replacement arrives', [...ab, ['focus-control', 'edit1'], ...history('c'),
    back, action('replace-r'), ['focus-control', 'edit2'], arrive(), ['frames']]),
];
