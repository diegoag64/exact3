/-
What a differential run compares: a canonical text of a configuration.

The Rust side (`semantics/difftest/src/observe.rs`) prints the runner's
state in exactly this form; the two texts are compared line by line.

  `== <step>`              the step that produced what follows
  `outcome ok|refused`
  `ran <handler|task|then|queue> <action> <ok|refused>`
                           each commit attempted, in order; a queue names
                           its mutation. Boot has none.
  `# <reason>`             after a refused outcome or `ran`;
                           commentary, never compared
  `slot <name> <value>`    each root slot, declaration order, mutations last
  `store <name> <value>`   each persisted state (LLP 1116 D5), declaration
                           order: what the device's store keeps for it,
                           which after every commit that stands is the
                           slot's value
  `derive <name> <value>`  each derive, declaration order
  `resource <name> <value>`
  `queued <name> <count>`   each `queue` mutation's waiting sends
  `command <name> <value>…` each command the step's commit issued
  `view <testId> <text>`   each element with a `testId`, in preorder, but
                           none inside a virtualized `list`: the runner
                           shows the rows its window lays out (a layout
                           fact), the semantics every row. An unopened
                           tab panel has no descendants to observe

Values: a number is `n` and its 16 hex digits of IEEE bits (every NaN is
`7ff8000000000000`); a string is quoted with `\"`, `\\`, `\n`, `\r`, `\t`
and `\u00xx` for the other controls; `true`, `false`, `()`, `none`,
`some(v)`, `[v,…]` for a list and `{v,…}` for a record.
-/
import Contract.Runtime

namespace Contract.Observe

def hex16 (n : UInt64) : String :=
  let digits := "0123456789abcdef".toList
  String.ofList ((List.range 16).reverse.map fun i =>
    digits.getD ((n >>> (UInt64.ofNat (4 * i))) &&& 0xf).toNat '0')

def quote (s : String) : String :=
  let body := s.foldl (fun acc c =>
    match c with
    | '"' => acc ++ "\\\""
    | '\\' => acc ++ "\\\\"
    | '\n' => acc ++ "\\n"
    | '\r' => acc ++ "\\r"
    | '\t' => acc ++ "\\t"
    | c => if c.toNat < 0x20 then
        acc ++ "\\u00" ++ String.ofList [ "0123456789abcdef".toList.getD (c.toNat / 16) '0',
                                         "0123456789abcdef".toList.getD (c.toNat % 16) '0']
      else acc.push c) ""
  "\"" ++ body ++ "\""

partial def value : Value → String
  | .num f => "n" ++ hex16 (Number.canonicalBits f)
  | .bool b => if b then "true" else "false"
  | .str s => quote s
  | .unit => "()"
  | .none => "none"
  | .some v => "some(" ++ value v ++ ")"
  | .list xs => "[" ++ ",".intercalate (xs.map value) ++ "]"
  | .record _ xs => "{" ++ ",".intercalate (xs.map value) ++ "}"

partial def viewLines : List VNode → List String
  | [] => []
  | n :: rest =>
    let here := match n.testId with
      | .some id => ["view " ++ quote id ++ " " ++ (n.text.map quote).getD "-"]
      | .none => []
    here ++ (if n.windowed then [] else viewLines n.children) ++ viewLines rest

def why : Err → String
  | .type w => "type: " ++ w
  | .pending => "pending"
  | .unbound x => "unbound: " ++ x
  | .unsupported w => "unsupported: " ++ w
  | .refused w => "refused: " ++ w

/-- The outcome line; a refusal's reason follows on a `#` line, which a
comparison skips (the runner names its reasons differently). -/
def outcome : Outcome → String
  | .ok => "outcome ok"
  | .refused e => "outcome refused\n# " ++ why e

/-- One attempted commit within an observed step (LLP 1148 D3). -/
structure Ran where
  kind : String
  action : String
  out : Outcome
  targetLive : Bool := true

/-- `dispatch` with the action attempted, including a refusal of its arguments. -/
def dispatchTrace (p : Program) (o : Oracle) (c : Config) (target : String) (event : String)
    (payload : Option Value) (site : Option TabId := none) : (Config × Outcome) × List Ran :=
  match findTarget target site c.view with
  | .none => ((c, .refused (.refused s!"no element `{target}`")), [])
  | .some n =>
    match n.handlers.find? (·.1 == event) with
    | .none => ((c, .refused (.refused s!"`{target}` has no {event} handler")), [])
    | .some (_, a, args) =>
      if payload.isSome && n.control.isSome then
        ((c, .refused (.unsupported s!"a payload for a `{n.control.getD ""}` control")), []) else
      let env : Env := { prog := p, slots := c.slots, derives := c.settled.derives,
                         resources := c.settled.resources, rows := rowSlots c.store n.rows,
                         now := c.now, idle := c.settled.idle }
      match evalList fuel env false n.locals args with
      | .error e => ((c, .refused e), [⟨"handler", a, .refused (.refused ("arguments refused: " ++ why e)), true⟩])
      | .ok vs =>
        let result := runAction p o c a (vs ++ payload.toList) n.rows
        (result, [⟨"handler", a, result.2, true⟩])

/-- `advance` with each attempted commit, in scheduling order. -/
def advanceTrace (p : Program) (o : Oracle) (c : Config) (t : F64)
    (site : Option TabId := none) : (Config × Outcome) × List Ran :=
  let due (c : Config) : Option (Timer × Nat) :=
    (c.timers.zipIdx).foldl (fun best (tm, i) =>
      if tm.next ≤ t then
        match best with
        | .none => Option.some (tm, i)
        | .some (b, j) => if tm.precedes b then Option.some (tm, i) else Option.some (b, j)
      else best) Option.none
  let pick (c : Config) : Option Clock := clockPick p c t ((due c).map (·.1.next))
  let finish (c : Config) : Config × Outcome :=
    ({ c with now := if t > c.now then t else c.now }, .ok)
  let ran (kind action : String) (out : Outcome) (c : Config) : Ran :=
    ⟨kind, action, out, site.all fun path => (findSite path c.view).isSome⟩
  -- At most `timerFireLimit` fires per advance (the runner's
  -- `TIMER_FIRE_LIMIT`), `then`s and queued sends counted; one more due is
  -- a refusal.
  let rec go : Nat → Config → (Config × Outcome) × List Ran
    | 0, c =>
      match pick c, due c with
      | .none, .none => (finish c, [])
      | _, _ => ((c, .refused (.refused "too many timer fires")), [])
    | n + 1, c =>
          match pick c with
      | .some (.next m w) =>
        let c := { c with nexts := c.nexts.filter (·.1 != m), now := if c.now < w then w else c.now }
        match nextCommit p o c m with
        | (c, .ok) =>
          let result := go n c
          (result.1, ran "queue" m .ok c :: result.2)
        | (c, out) => ((c, out), [ran "queue" m out c])
      | .some (.andThen m w a) =>
        let c := { c with armed := c.armed.filter (·.1 != m), now := if c.now < w then w else c.now }
        match runAction p o c a [] [] with
        | (c, .ok) =>
          let result := go n c
          (result.1, ran "then" a .ok c :: result.2)
        | (c, out) => ((c.armNexts p, out), [ran "then" a out c])
      | .none =>
      match due c with
      | .none => (finish c, [])
      | .some (tm, i) =>
        if tm.change && n + 1 < timerFireLimit then ((c, .ok), []) else
        let timers := c.timers.set i tm.fired
        let c := { c with timers, now := if tm.change && tm.next < c.now then c.now else tm.next }
        match runAction p o c tm.action [] [] with
        | (c, .ok) =>
          let result := if tm.change then ((c, .ok), []) else go n c
          (result.1, ran "task" tm.action .ok c :: result.2)
        | (c, out) => ((c, out), [ran "task" tm.action out c])
  if t < c.now then ((c, .ok), []) else go timerFireLimit c

private theorem advanceTrace_go_result {p o due pick finish ran} (n : Nat) (c : Config) :
    (advanceTrace.go p o due pick finish ran n c).1 = advance.go p o due pick finish n c := by
  induction n generalizing c with
  | zero =>
    cases hp : pick c <;> cases hd : due c <;> simp [advanceTrace.go, advance.go, hp, hd]
  | succ n ih =>
    cases hp : pick c with
    | some work =>
      cases work <;> simp only [advanceTrace.go, advance.go, hp] <;> split <;> simp_all
    | none =>
      cases hd : due c with
      | none => simp [advanceTrace.go, advance.go, hp, hd]
      | some timer =>
        obtain ⟨tm, i⟩ := timer
        simp only [advanceTrace.go, advance.go, hp, hd]
        split
        · simp_all
        · split
          · by_cases change : tm.change = true <;> simp_all
          · simp_all

theorem advanceTrace_result (p : Program) (o : Oracle) (c : Config) (t : F64)
    (site : Option TabId) : (advanceTrace p o c t site).1 = advance p o c t := by
  unfold advanceTrace advance
  split
  · rfl
  · exact advanceTrace_go_result _ _

/-- Land the armed `then`s and queued sends at the current clock, without timers. -/
def land (p : Program) (o : Oracle) (c : Config) : (Config × Outcome) × List Ran :=
  let due (c : Config) : Option (Timer × Nat) :=
    (c.timers.zipIdx).foldl (fun best (tm, i) =>
      if tm.change && tm.next ≤ c.now then
        match best with
        | .none => some (tm, i)
        | .some (b, j) => if tm.precedes b then some (tm, i) else some (b, j)
      else best) none
  let pick (c : Config) := clockPick p c c.now ((due c).map (·.1.next))
  let rec go : Nat → Config → (Config × Outcome) × List Ran
    | 0, c =>
      match pick c with
      | .none => ((c, .ok), [])
      | .some _ => ((c, .refused (.refused "too many timer fires")), [])
    | n + 1, c =>
          match pick c with
      | .some (.next m _) =>
        let c := { c with nexts := c.nexts.filter (·.1 != m) }
        match nextCommit p o c m with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"queue", m, .ok, true⟩ :: ran)
        | (c, out) => ((c, out), [⟨"queue", m, out, true⟩])
      | .some (.andThen m _ a) =>
        let c := { c with armed := c.armed.filter (·.1 != m) }
        match runAction p o c a [] [] with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"then", a, .ok, true⟩ :: ran)
        | (c, out) => ((c.armNexts p, out), [⟨"then", a, out, true⟩])
      | .none =>
        match due c with
        | .none => ((c, .ok), [])
        | .some (tm, i) =>
          if n + 1 < timerFireLimit then ((c, .ok), []) else
          let c := { c with timers := c.timers.set i tm.fired, now := if tm.change && tm.next < c.now then c.now else tm.next }
          let (c, out) := runAction p o c tm.action [] []
          ((c, out), [⟨"task", tm.action, out, true⟩])
  go timerFireLimit c

/-- A commit's outcome uses the same reasons as the step's. -/
def Ran.line (r : Ran) : String :=
  let head := "ran " ++ r.kind ++ " " ++ r.action ++ " "
  match r.out with
  | .ok => head ++ "ok"
  | .refused e => head ++ "refused\n# " ++ why e

/-- The label, outcome and attempted commits, then the state, commands
issued since `commandsBefore`, and view. After a refusal they are the
configuration the step left, which the next step starts from. -/
def lines (p : Program) (label : String) (c : Config) (out : Outcome) (commandsBefore : Nat) (ran : List Ran := []) :
    List String :=
  let head := ["== " ++ label, outcome out] ++ ran.map Ran.line
  head ++
    ((c.slots.filter fun (x, _) => p.locale != .some x && x != Format.formatSlot).map fun (x, v) =>
      "slot " ++ x ++ " " ++ value v) ++
    ((p.states.filter (·.persist)).filterMap fun st => (lookup st.name c.slots).map fun v =>
      "store " ++ st.name ++ " " ++ value v) ++
    (p.derives.filterMap fun d => (lookup d.name c.settled.derives).map fun v =>
      "derive " ++ d.name ++ " " ++ value v) ++
    (p.resources.filterMap fun r => (lookup r.name c.settled.resources).map fun v =>
      "resource " ++ r.name ++ " " ++ value v) ++
    ((p.mutations.filter (·.queue)).map fun m =>
      "queued " ++ m.name ++ " " ++ toString ((c.queued.filter (·.1 == m.name)).length)) ++
    ((c.commands.drop commandsBefore).map fun (n, vs) =>
      "command " ++ n ++ String.join (vs.map (" " ++ value ·))) ++
    viewLines c.view

/-- A host event, as a script names it. -/
inductive Event where
  | tap (target : String)
  | change (target : String) (text : String)
  | clock (ms : F64)
  /-- Any other event with an optional payload (`hover`, `key`, …). -/
  | other (target event : String) (payload : Option Value)
  deriving Inhabited

def Event.label : Event → String
  | .tap t => "tap " ++ quote t
  | .change t s => "type " ++ quote t ++ " " ++ quote s
  | .clock ms => "clock +" ++ Number.jsToString ms
  | .other t e _ => e ++ " " ++ quote t

def firstRefusal (first next : Outcome) : Outcome :=
  match first with
  | .ok => next
  | .refused _ => first

def resumeInput (out : Outcome) (due : Unit → Bool) : Bool :=
  match out with
  | .ok => due ()
  | .refused e => e != .refused "too many timer fires"

def Ran.committed (r : Ran) : Bool :=
  match r.out with
  | .ok => true
  | .refused _ => false

/-- Continue at the input's arrival after a yield or recoverable refusal.
A clock seek alone still stops at the first refusal or change-task boundary. -/
def advanceInput (advance : α → (α × Outcome) × List Ran) (due : α → Bool) :
    Nat → Nat → α → Outcome → (α × Outcome) × List Ran
  | 0, _, c, first =>
    ((c, firstRefusal first (.refused (.refused "too many timer fires"))), [])
  | n + 1, committed, c, first =>
    let ((next, out), ran) := advance c
    let first := firstRefusal first out
    -- Count successful due fires at this arrival, including queued sends and continuations.
    let committed := committed + ran.countP Ran.committed
    if resumeInput out (fun _ => due next) then
      if committed >= timerFireLimit then
        ((next, firstRefusal first (.refused (.refused "too many timer fires"))), ran)
      else
        let (result, more) := advanceInput advance due n committed next first
        (result, ran ++ more)
    else ((next, first), ran)

def inputDue (cutoff : F64) (timers : List Timer) (armed nexts : List (String × F64)) : Bool :=
  timers.any (fun tm => tm.next ≤ cutoff) ||
    armed.any (fun (_, w) => w ≤ cutoff) || nexts.any (fun (_, w) => w ≤ cutoff)

/-- What typing into `target` dispatches: `input` where the element has an
`input` handler, else `change`, as the hosts and `CompSem.cstep` deliver it. -/
def typed (c : Config) (target : String) : String :=
  if ((findTestId target c.view).map fun n => n.handlers.any (·.1 == "input")).getD false then
    "input"
  else "change"

def dueBeforeInput (p : Program) (o : Oracle) (c : Config) (site : TabId) :
    (Config × Outcome) × List Ran :=
  advanceInput (fun s => advanceTrace p o s c.now (some site))
    (fun s => inputDue c.now s.timers s.armed s.nexts) timerFireLimit 0 c .ok

/-- Host delivery keeps the arrival's live site through the due commits. -/
def dispatchAtWith (deliver : Config → Option TabId → (Config × Outcome) × List Ran)
    (p : Program) (o : Oracle) (c : Config) (target event : String) : (Config × Outcome) × List Ran :=
  match findTestId target c.view with
  | .none => deliver c none
  | .some n =>
    if (n.handlers.find? (·.1 == event)).isNone then deliver c none else
    let due := dueBeforeInput p o c n.navigation.path
    if !due.2.all (·.targetLive) then
      ((due.1.1, .refused (.refused s!"input target `{target}` was removed")), due.2)
    else
      let handled := deliver due.1.1 (some n.navigation.path)
      ((handled.1.1, match handled.1.2 with | .ok => due.1.2 | out => out), due.2 ++ handled.2)

def dispatchAtTrace (p : Program) (o : Oracle) (c : Config) (target event : String)
    (payload : Option Value) : (Config × Outcome) × List Ran :=
  dispatchAtWith (fun s site => dispatchTrace p o s target event payload site) p o c target event

def dispatchAt (p : Program) (o : Oracle) (c : Config) (target event : String)
    (payload : Option Value) : Config × Outcome :=
  (dispatchAtWith (fun s site => (dispatch p o s target event payload site, [])) p o c target event).1

def step (p : Program) (o : Oracle) (c : Config) : Event → Config × Outcome
  | .tap t => dispatchAt p o c t "press" .none
  | .change t s => dispatchAt p o c t (typed c t) (.some (.str s))
  | .clock ms => advance p o c (c.now + ms)
  | .other t e v => dispatchAt p o c t e v

def stepTrace (p : Program) (o : Oracle) (c : Config) : Event → (Config × Outcome) × List Ran
  | .tap t => dispatchAtTrace p o c t "press" .none
  | .change t s => dispatchAtTrace p o c t (typed c t) (.some (.str s))
  | .clock ms => advanceTrace p o c (c.now + ms)
  | .other t e v => dispatchAtTrace p o c t e v

/-- Script delivery includes `land`; the event type used by the existing theorems stays unchanged. -/
inductive ScriptEvent where
  | tap (target : String)
  | change (target : String) (text : String)
  | clock (ms : F64)
  | other (target event : String) (payload : Option Value)
  | land

def ScriptEvent.event : ScriptEvent → Option Event
  | .tap t => .some (.tap t)
  | .change t s => .some (.change t s)
  | .clock ms => .some (.clock ms)
  | .other t e v => .some (.other t e v)
  | .land => .none

def ScriptEvent.label (e : ScriptEvent) : String :=
  match e.event with
  | .some event => event.label
  | .none => "land"

#guard ScriptEvent.land.label == "land"

def ScriptEvent.ofEvent : Event → ScriptEvent
  | .tap t => .tap t
  | .change t s => .change t s
  | .clock ms => .clock ms
  | .other t e v => .other t e v

-- Structural equality includes hidden scheduling state and compares F64 bits,
-- including NaNs and signed zeros; observation text alone omits that state.
deriving instance Repr for TabInfo
deriving instance Repr for Settled
deriving instance Repr for VNode
deriving instance Repr for Timer
deriving instance Repr for Config
deriving instance Repr for Outcome

/-- Check the complete result, including state the observation does not print. -/
def checkedLines (p : Program) (label : String) (result twin : Config × Outcome)
    (before : Nat) (ran : List Ran) : List String :=
  if reprStr result == reprStr twin then lines p label result.1 result.2 before ran
  else ["== " ++ label, outcome result.2] ++ ran.map Ran.line ++ ["trace disagrees"]

#guard let c : Config := default
  (checkedLines default "clock +0" (c, .ok) ({ c with armed := [("m", 0)] }, .ok) 0 []).contains "trace disagrees"
#guard let c : Config := default
  (checkedLines default "tap" (c, .ok) (c, .refused (.refused "x")) 0 []).contains "trace disagrees"
#guard let c : Config := { (default : Config) with now := F64.ofBits 0x7ff8000000000000 }
  !(checkedLines default "land" (c, .ok) (c, .ok) 0 []).contains "trace disagrees"

/-- An `input` whose handlers are `events`, each calling the action of its name. -/
private def typingProgram (events : List String) : Program :=
  { states := [{ name := "text", ty := .string, init := .str "" }],
    actions := [
      { name := "input", params := [("value", .string)],
        body := [.assign "text" (.var "value")] },
      { name := "change", params := [("value", .string)],
        body := [.assign "text" (.str "changed")] }],
    view := [.element "column" [] [] [] [
      .element "input" [] [("testId", .str "field")]
        (events.map fun e => (e, e, [])) []]] }

-- Typing reaches an `input` handler first and a `change` handler without one,
-- in `step` (what LowerCheck replays) and its traced twin alike.
#guard [(["input"], "typed"), (["change"], "changed"), (["change", "input"], "typed")].all
  fun (handlers, expected) =>
    let p := typingProgram handlers
    let (c, _) := boot p {}
    let holds (r : Config × Outcome) := match r with
      | (c, .ok) => (lookup "text" c.slots).any (Value.same (.str expected))
      | _ => false
    holds (step p {} c (.change "field" "typed"))
      && holds (stepTrace p {} c (.change "field" "typed")).1

/-- Boot, then every script event. The originals own the state and outcome;
a traced twin that disagrees replaces the configuration with a failing line. -/
def runScript (p : Program) (o : Oracle) (events : List ScriptEvent) : List String := Id.run do
  let (c, out) := boot p o
  match out with
  | .ok => pure ()
  | _ => return ["== boot", outcome out]
  let mut acc := lines p "boot" c out 0
  let mut c := c
  for e in events do
    let before := c.commands.length
    let (label, result, twin, ran) := match e.event with
      | .some ev =>
        let (twin, ran) := stepTrace p o c ev
        (ev.label, step p o c ev, twin, ran)
      | .none =>
        let (result, ran) := land p o c
        (e.label, result, result, ran)
    acc := acc ++ checkedLines p label result twin before ran
    c := result.1
  return acc

/-- Observation of the event vocabulary used by component comparison and theorems. -/
def run (p : Program) (o : Oracle) (events : List Event) : List String :=
  runScript p o (events.map ScriptEvent.ofEvent)

end Contract.Observe
