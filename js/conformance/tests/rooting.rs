use exact_js_conformance::{Case, Expect};

#[test]
fn the_key_snapshot_survives_getters_that_replace_dictionary_keys() {
    let case = Case {
        body:
            "let source={};
               for(let i=0;i<65;i++) source['field'+i]=i;
               Object.defineProperty(source,'before',{enumerable:true,get(){
                   delete source['retained-key'];
                   source['different'+'-key']=18;
                   source['retained'+'-key']=19;
                   return {};
               }});
               source['retained'+'-key']=0;
               const entries=Object.entries(source);
               return entries.length===67 && entries[66][0]==='retained-key' && entries[66][1]===19",
        expect: Expect::Truth,
    };
    assert_eq!(case.run(), Ok(()));
}

#[test]
fn await_retains_thenable_results_through_reentry() {
    let case = Case {
        body: "async function f() {
                   const value=await {get then() {return resolve=>resolve({only:[19]})}};
                   return value.only[0];
               }
               f().then(value=>$DONE(value===19 ? undefined : value),$DONE);",
        expect: Expect::Async,
    };
    assert_eq!(case.run(), Ok(()));
}

#[test]
fn a_constructor_keeps_the_prototype_returned_by_a_getter() {
    let case = Case {
        body: "function F() {}
               const newTarget=new Proxy(F, {get(t,k) {
                   if(k==='prototype') return {marker:19};
                   return t[k];
               }});
               return Reflect.construct(F,[],newTarget).marker===19",
        expect: Expect::Truth,
    };
    assert_eq!(case.run(), Ok(()));
}
