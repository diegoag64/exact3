// Generated from the module shape declarations.
declare module "notes:types" {
  export interface Note {
    text: string;
    due: (string | null | undefined);
  }
  export interface Exports {
    persist: (text: string) => Promise<number>;
  }
  type Check<T extends Exports> = T;
  type Entry = Check<typeof import("./notes")>;
}
declare module "notes:store" {
  export function save(rows: Array<import("notes:types").Note>): Promise<(null | void)>;
}
