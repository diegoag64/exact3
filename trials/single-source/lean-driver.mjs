import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { root, out, entries } from './compiler.mjs';
export function leanDrivers() {
  for(const form of ['A','B','C']) {
    const rules=readFileSync(resolve(out,form,'Rules.lean'),'utf8');
    const roots=entries.all;
    const dispatch=roots.map(name=>{
      const arity={router:5,resource:5,formatting:3,empty_resource:0,empty_router:0}[name]??1;
      return `| "${name}" => ${name} ${Array.from({length:arity},(_,i)=>`args[${i}]!`).join(' ')}`;
    }).join('\n');
    const body=`import Oracle\n${rules.replace('import Support\n','')}\nnamespace Trial\ndef dispatch (name : String) (args : List V) : V := match name with\n${dispatch}\n| _ => panic! "unknown rule; use a declared function"\nend Trial\nopen Trial\ndef process (j : Lean.Json) : Except String Lean.Json := do\n let name ← j.getObjValAs? String "fn"\n let raw ← (j.getObjVal? "args") >>= Lean.Json.getArr?\n let args ← raw.toList.mapM (fromJson 128)\n let location := (j.getObjValAs? String "location").toOption.getD ""\n return .arr #[toJson (dispatch name args),toJson (oracle name args location)]\ndef main : IO Unit := do\n let stdin ← IO.getStdin\n let stdout ← IO.getStdout\n repeat\n  let line ← stdin.getLine\n  if line.isEmpty then break\n  let result := Lean.Json.parse line >>= process\n  match result with\n  | .ok j => stdout.putStrLn j.compress\n  | .error e => throw (IO.userError e)\n`;
    writeFileSync(resolve(out,form,'Main.lean'),body);
    writeFileSync(resolve(out,form,'Proofs.lean'),rules+'\n'+readFileSync(resolve(root,'support/proofs.lean.txt'),'utf8'));
  }
}
if(import.meta.main)leanDrivers();
