// Keep shared-reference boundaries visible to the optimizer. When both sides
// of the FFI use ThinLTO, an incorrect readonly attribute loses these stores.
#[inline(never)]
fn write_direct(info: &v8::FunctionCallbackInfo) {
  v8::ReturnValue::from_function_callback_info(info).set_int32(23);
}

#[inline(never)]
fn write_parts(info: &v8::FunctionCallbackInfo) {
  info.get_parts().return_value.set_int32(37);
}

#[inline(never)]
fn write_property(info: &v8::PropertyCallbackInfo<v8::Value>) {
  v8::ReturnValue::from_property_callback_info(info).set_int32(41);
}

#[test]
fn callback_return_slots() {
  unsafe extern "C" fn direct(info: *const v8::FunctionCallbackInfo) {
    // SAFETY: V8 provides the frame for the lifetime of this callback.
    write_direct(unsafe { &*info });
  }

  unsafe extern "C" fn parts(info: *const v8::FunctionCallbackInfo) {
    // SAFETY: V8 provides the frame for the lifetime of this callback.
    write_parts(unsafe { &*info });
  }

  unsafe extern "C" fn getter(
    _: u32,
    info: *const v8::PropertyCallbackInfo<v8::Value>,
  ) -> v8::Intercepted {
    // SAFETY: V8 provides the frame for the lifetime of this callback.
    write_property(unsafe { &*info });
    v8::Intercepted::kYes
  }

  v8::V8::initialize_platform(v8::new_default_platform(0, false).make_shared());
  v8::V8::initialize();
  let isolate = &mut v8::Isolate::new(Default::default());
  v8::scope!(let scope, isolate);
  let context = v8::Context::new(scope, Default::default());
  let scope = &mut v8::ContextScope::new(scope, context);
  let receiver = context.global(scope).into();
  let direct = v8::Function::new_raw(scope, direct).unwrap();
  let parts = v8::Function::new_raw(scope, parts).unwrap();
  let template = v8::ObjectTemplate::new(scope);
  template.set_indexed_property_handler(
    v8::IndexedPropertyHandlerConfiguration::new().getter_raw(getter),
  );
  let object = template.new_instance(scope).unwrap();

  let values = [
    direct.call(scope, receiver, &[]).unwrap(),
    parts.call(scope, receiver, &[]).unwrap(),
    object.get_index(scope, 0).unwrap(),
  ];
  assert_eq!(
    values.map(|value| value.to_rust_string_lossy(scope)),
    ["23", "37", "41"]
  );
}
