import Contract.Value
import Lean

namespace Trial
open Contract
inductive V where
  | num (x : F64)
  | str (x : String)
  | bool (x : Bool)
  | empty
  | cons (head tail : V)
  | nil
  deriving Inhabited, Repr, BEq, DecidableEq

def n (x : Int) : V := .num (if x < 0 then -(F64.ofNat x.natAbs) else F64.ofNat x.toNat)
def s (x : String) : V := .str x
def b (x : Bool) : V := .bool x
def a (xs : List V) : V := xs.foldr V.cons V.empty
def nil : V := .nil
def number : V → F64 | .num x => x | _ => panic! "expected number; fix the source type"
def items : V → List V | .empty => [] | .cons x xs => x :: items xs | _ => panic! "expected list; fix the source type"
def truth : V → Bool | .bool x => x | _ => panic! "expected bool; fix the source guard"
def nth (xs i : V) : V := match xs with
  | .empty => .nil
  | .cons x tail => ((items (.cons x tail))[(number i).toNat]?).getD .nil
  | .nil => .nil
  | _ => panic! "expected list or absent value; fix the source access"
def put (xs i x : V) : V := a ((items xs).set (number i).toNat x)
def len (xs : V) : V := .num (F64.ofNat (items xs).length)
def append (xs x : V) : V := a (items xs ++ [x])
def take (xs i : V) : V := a ((items xs).take (number i).toNat)
def indexed (xs : V) : V := a ((items xs).zipIdx.map fun (x,i) => a [.num (F64.ofNat i),x])
def fold (xs acc : V) (f : V → V → V) : V := (items xs).foldl f acc
def is_arr : V → V | .empty | .cons _ _ => b true | _ => b false
mutual
  def veq : V → V → Bool
    | .num x, .num y => x == y
    | .str x, .str y => x == y
    | .bool x, .bool y => x == y
    | .nil, .nil => true
    | .empty, .empty => true
    | .cons x xs, .cons y ys => veq x y && veq xs ys
    | _, _ => false
  def listEq : List V → List V → Bool
    | [], [] => true
    | x :: xs, y :: ys => veq x y && listEq xs ys
    | _, _ => false
end

def eq (x y : V) : V := b (veq x y)
def ne (x y : V) : V := b (!veq x y)
def lt (x y : V) : V := b (F64.lt (number x) (number y))
def le (x y : V) : V := b (F64.le (number x) (number y))
def both (x y : V) : V := b (truth x && truth y)
def either (x y : V) : V := b (truth x || truth y)
def neg (x : V) : V := b (!truth x)
def add (x y : V) : V := .num (number x + number y)
def sub (x y : V) : V := .num (number x - number y)
def mul (x y : V) : V := .num (number x * number y)
def div (x y : V) : V := .num (number x / number y)
def rem (x y : V) : V := .num (F64.fmod (number x) (number y))
def flr (x : V) : V := .num (number x).floor
def trunc (x : V) : V := .num (Number.trunc (number x))
def finite (x : V) : V := b (number x).isFinite
def utf16 : V → V | .str x => .num (F64.ofNat (Str.utf16Length x)) | _ => panic! "expected text; fix the source type"
def cat : V → V → V | .str x, .str y => s (x ++ y) | _, _ => panic! "expected text; fix the source type"
def decimal (x : V) : V := s (toString (number x).toNat)
def seq (x : V) : V := a ((List.range (number x).toNat).map fun i => .num (F64.ofNat i))

def fromJson : Nat → Lean.Json → Except String V
  | 0, _ => .error "value depth exceeded; reduce the input"
  | _, .null => .ok .nil
  | _, .bool x => .ok (.bool x)
  | _, .str x => .ok (.str x)
  | fuel+1, .arr xs => a <$> xs.toList.mapM (fromJson fuel)
  | _, .obj xs => do
    let some (.str bits) := xs["$bits"]? | throw "expected number bits"
    let some word := bits.toNat? | throw "expected unsigned decimal bits"
    return .num (F64.ofBits (UInt64.ofNat word))
  | _, _ => .error "numeric inputs require bits; fix the wire encoder"

mutual
 def toJson : V → Lean.Json
  | .nil => .null
  | .str x => .str x
  | .bool x => .bool x
  | .num x => Lean.Json.mkObj [("$bits", .str (toString x.toBits.toNat))]
  | .empty => .arr #[]
  | .cons x xs => .arr (#[toJson x] ++ (toJsonList xs).toArray)
 def toJsonList : V → List Lean.Json
  | .empty => []
  | .cons x xs => toJson x :: toJsonList xs
  | _ => panic! "list tail required; fix the source constructor"
end
end Trial
