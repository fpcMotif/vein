use crate::js::val::*;
use crate::js::vm::{BuiltinClosure, Microtask, ObjectKind, ResumeKind, Vm};

pub fn init_builtins_ext(vm: &mut Vm) {
    crate::js::ext_async::init(vm);
    crate::js::ext_collections::init(vm);
    crate::js::ext_data::init(vm);
}

pub fn run_builtin_closure(
    vm: &mut Vm,
    cl: BuiltinClosure,
    this_val: Val,
    args: &[Val],
) -> Result<Val, Val> {
    match cl {
        BuiltinClosure::ProxyRevoke { proxy } => {
            if let ObjectKind::Proxy(p) = &mut vm.obj_mut(proxy).kind {
                p.target = None;
                p.handler = None;
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::IntlBoundFormat { formatter, is_date } => {
            crate::js::ext_data::run_intl_format(vm, formatter, is_date, args)
        }
        other => crate::js::ext_async::run_async_closure(vm, other, this_val, args),
    }
}

pub fn step_async_function(vm: &mut Vm, gen_id: ObjId, kind: ResumeKind, arg: Val) {
    crate::js::ext_async::step_async_function(vm, gen_id, kind, arg);
}

pub fn execute_microtask(vm: &mut Vm, task: Microtask) {
    crate::js::ext_async::execute_microtask(vm, task);
}

pub fn create_regexp_obj(vm: &mut Vm, pattern: &str, flags: &str) -> Result<Val, Val> {
    crate::js::ext_async::create_regexp_obj(vm, pattern, flags)
}
