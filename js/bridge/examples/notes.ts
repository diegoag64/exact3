import { save } from "notes:store";

export async function persist(text: string): Promise<number> {
    const started = Date.now();
    const rows = [{ text, due: null }, { due: "tomorrow", text: "review" }];
    await save(rows);
    await new Promise<void>(done => setTimeout(done, 50));
    return Date.now() - started;
}
