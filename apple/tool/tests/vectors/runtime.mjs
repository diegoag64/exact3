import { execFileSync } from 'node:child_process';

// The product's twelve cells use the pixel tolerances calibrated at both scales
// in light and dark on this runtime. A different runtime needs a new comparison.
export const calibratedRuntime = 'com.apple.CoreSimulator.SimRuntime.iOS-26-5';
export const pixelDevices = [[2, 'iPhone-SE-3rd-generation'], [3, 'iPhone-17']]
  .map(([scale, name]) => [scale, `com.apple.CoreSimulator.SimDeviceType.${name}`]);
export const deviceTypes = pixelDevices.map(([, type]) => type);

export function requireRuntime(runtimes) {
  const found = runtimes.find(r => r.identifier === calibratedRuntime && r.isAvailable
    && r.platform === 'iOS' && deviceTypes.every(type =>
      (r.supportedDeviceTypes ?? []).some(d => d.identifier === type)));
  if (!found) throw Error(`vectors pixels requires ${calibratedRuntime} for both device scales; install it with xcodebuild -downloadPlatform iOS -buildVersion 26.5, then select it with VECTORS_RUNTIME=${calibratedRuntime}`);
  return found.identifier;
}

export function platformRuntime() {
  return requireRuntime(JSON.parse(execFileSync('xcrun', ['simctl', 'list', 'runtimes', '-j'])).runtimes);
}

if (import.meta.main) platformRuntime();
