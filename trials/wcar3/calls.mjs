import { record } from './value.mjs';

// Initial values in Caltrain's authored plan. The location itself is an app call.
export const epoch = 1787915400000;
export const location = record(37.3947, -122.0763);
export const seeds = {
  location: record('defaultLocation', []),
  station: record('station', ['mv', location]),
  north: record('board', ['mv', 'north', epoch]),
  south: record('board', ['mv', 'south', epoch]),
  nearest: record('nearest', [location, 3]),
  stations: record('stations', [location]),
  empty: record('search', ['', location]),
};
export const search = query => record('search', [query, location]);
export const station = id => record('station', [id, location]);
export const board = (id, direction, ms) => record('board', [id, direction, ms]);
export const typed = search('san');
