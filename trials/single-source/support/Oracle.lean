import Support
import Contract.Runtime
namespace Trial
open Contract

def text : V → String | .str x => x | _ => panic! "expected text; fix the oracle input"
mutual
 def toValue : V → Value
  | .num x => .num x | .str x => .str x | .bool x => .bool x
  | .empty => .list []
  | .cons x xs => .list (toValue x :: toValueTail xs)
  | .nil => .none
 def toValueTail : V → List Value
  | .empty => []
  | .cons x xs => toValue x :: toValueTail xs
  | _ => panic! "list tail required; fix the source constructor"
end
def toValues (xs : List V) : List Value := xs.map toValue
mutual
 def ofValue : Value → V
  | .num x => .num x | .str x => .str x | .bool x => .bool x
  | .list xs => a (ofValues xs)
  | .none => a [s "none"] | .some x => a [s "some",ofValue x]
  | _ => panic! "unsupported value; extend the oracle adapter"
 def ofValues : List Value → List V
  | [] => [] | x :: xs => ofValue x :: ofValues xs
end

def routeTable : Route.Table := [
 {name:="home",pattern:="/",tab:=true},
 {name:="detail",pattern:="/d",parent:=some 0},
 {name:="leaf",pattern:="/d/l",parent:=some 1},
 {name:="search",pattern:="/s",tab:=true},
 {name:="other",pattern:="/s/o",parent:=some 3}]

def inEntry (e : V) : Route.Entry := {
 id := (number (nth e (n 0))).toNat,
 name := text (nth e (n 1)), url := text (nth e (n 2)), tab := text (nth e (n 3)),
 params := [], fragment := text (nth e (n 5)) }
def inRouter (r : V) : Route.Router := {
 tab := text (nth r (n 0)), next := (number (nth r (n 2))).toNat,
 tabs := (items (nth r (n 1))).map fun t => {
  name := text (nth t (n 0)), stack := (items (nth t (n 1))).map inEntry } }
def outRouter (r : Route.Router) : V := a [s r.tab,
 a (r.tabs.map fun t => a [s t.name,a (t.stack.map fun e =>
 a [.num (F64.ofNat e.id),s e.name,s e.url,s e.tab,a [],s e.fragment])]),.num (F64.ofNat r.next)]

def sourceExpr (x : V) : Expr := match x with
 | .num x => .num x.toBits | .bool x => .bool x | _ => panic! "numeric resource arguments required"
def oracleResource (args : List V) : V := Id.run do
 let r := args[0]!
 let gate := truth args[1]!
 let inputs := items args[2]!
 let p : Program := { resources := [{ name := "r", source := "source", ty := .number, args := inputs.map sourceExpr, gate := some (.bool gate) }] }
 let prev : Settled := { resources := [("r",toValue (nth r (n 0)))], args := if nth r (n 1) == .nil then [] else [("r",toValues (items (nth r (n 1))))] }
 let o : Oracle := {answers := [("source",toValues inputs,toValue args[4]!)]}
 match settle p o [] 0 prev (if truth args[3]! then ["r"] else []) with
 | .error _ => panic! "resource oracle refused; keep arguments finite"
 | .ok next =>
   let some value := lookup "r" next.resources | panic! "resource absent after settlement; fix the oracle adapter"
   let held := if gate then
     match next.args.find? (·.1 == "r") with
     | some (_, xs) => a (ofValues xs)
     | none => panic! "answered arguments absent; fix the oracle adapter"
    else .nil
   return a [ofValue value, held, b (next.idle.contains "r")]

def oracle (name : String) (args : List V) (location : String) : V := Id.run do
 if name == "router" then
   let r := inRouter args[0]!
   let result : Except String Route.Router := match text args[1]! with
    | "open" => Route.«open» routeTable r location
    | "push" => Route.push routeTable r location
    | "replace" => Route.replace routeTable r location
    | "back" => .ok (Route.back r)
    | "select" => Route.select r location
    | "go" => Route.go routeTable r location
    | _ => .error "unknown verb"
   return outRouter (match result with | .ok out => out | .error _ => r)
 if name == "resource" then return oracleResource args
 let f := match name with
  | "numeric" => "floor" | "text_len" => "length" | "collection" => "first"
  | "refusing" => "range" | "formatting" => "formatTime" | _ => "unknown"
 let values := if name == "formatting" then
  [toValue args[0]!,toValue args[1]!,.str (if truth args[2]! then "2-digit" else "short"),.str ""] else toValues args
 match Contract.stdlib {prog := {}, slots := []} f values with
 | .ok x => return ofValue x
 | .error (.refused _) => return a [s "error",s "range-count"]
 | .error (.unsupported _) => return a [s "outside",s "list-bound"]
 | .error _ => panic! "stdlib oracle failed; fix the input types"
end Trial
