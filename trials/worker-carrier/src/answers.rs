use std::env;
#[cfg(any(feature = "inspect", feature = "native", feature = "bake"))]
use std::fs;
#[cfg(any(feature = "native", feature = "bake"))]
use std::path::Path;

#[cfg(feature = "inspect")]
mod inspect;

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        #[cfg(feature = "inspect")]
        Some("inspect") => {
            let path = args.next().expect("inspect needs a module");
            assert!(args.next().is_none());
            println!("{}", inspect::module(&fs::read(path).unwrap()));
        }
        #[cfg(feature = "native")]
        Some("native") => {
            use exact_runner::DataSource;
            batch(args, |_, input| {
                let call = exact_plan::Value::from_bytes(input).unwrap();
                let exact_plan::Value::Record(call) = call else {
                    panic!("expected call record");
                };
                let [source, exact_plan::Value::List(arguments)] = &*call else {
                    panic!("expected source and argument list");
                };
                caltrain_data::Caltrain
                    .query(source.as_str().unwrap(), arguments)
                    .unwrap()
                    .to_bytes()
            });
        }
        #[cfg(feature = "bake")]
        Some("bake") => {
            let path = args.next().expect("bake needs a module");
            let mut config = wasmi::Config::default();
            config.consume_fuel(true);
            let engine = wasmi::Engine::new(&config);
            let module = wasmi::Module::new(&engine, &fs::read(path).unwrap()).unwrap();
            assert!(module.imports().next().is_none(), "bake has imports");
            let linker = wasmi::Linker::new(&engine);
            batch(args, |_, input| bake(&engine, &linker, &module, input));
        }
        _ => panic!("use inspect MODULE, native OUTDIR INPUT..., or bake MODULE OUTDIR INPUT..."),
    }
}

#[cfg(any(feature = "native", feature = "bake"))]
fn batch(mut args: impl Iterator<Item = String>, mut answer: impl FnMut(&Path, &[u8]) -> Vec<u8>) {
    let out = args.next().expect("output directory");
    fs::create_dir_all(&out).unwrap();
    let mut count = 0;
    for file in args {
        let file = Path::new(&file);
        let response = answer(file, &fs::read(file).unwrap());
        fs::write(Path::new(&out).join(file.file_name().unwrap()), response).unwrap();
        count += 1;
    }
    assert!(count > 0, "no calls");
}

#[cfg(feature = "bake")]
fn bake(
    engine: &wasmi::Engine,
    linker: &wasmi::Linker<wasmi::StoreLimits>,
    module: &wasmi::Module,
    input: &[u8],
) -> Vec<u8> {
    use exact_plan::Value;
    let limits = wasmi::StoreLimitsBuilder::new()
        .memory_size(64 << 20)
        .build();
    let mut store = wasmi::Store::new(engine, limits);
    store.limiter(|limits| limits);
    store.set_fuel(10_000_000).unwrap();
    let instance = linker
        .instantiate(&mut store, module)
        .unwrap()
        .ensure_no_start(&mut store)
        .unwrap();
    let memory = instance.get_memory(&store, "memory").unwrap();
    let alloc = instance
        .get_typed_func::<u32, u32>(&store, "alloc")
        .unwrap();
    let answer = instance
        .get_typed_func::<(u32, u32), u64>(&store, "answer")
        .unwrap();
    let len = u32::try_from(input.len()).unwrap();
    let request = alloc.call(&mut store, len).unwrap();
    memory.write(&mut store, request as usize, input).unwrap();
    let result = answer.call(&mut store, (request, len)).unwrap();
    let offset = result as u32 as usize;
    let length = (result >> 32) as usize;
    assert!(length <= 16 << 20, "bake answer exceeds 16 MiB");
    let end = offset
        .checked_add(length)
        .expect("bake response span overflows");
    let bytes = memory
        .data(&store)
        .get(offset..end)
        .expect("bake answer span is outside linear memory");
    let Value::Record(reply) = Value::from_bytes(bytes).unwrap() else {
        panic!("expected reply record");
    };
    let [Value::Bool(true), value] = &*reply else {
        panic!("failed bake");
    };
    value.to_bytes()
}
