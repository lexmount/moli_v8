// Copyright 2026 the Moli authors. MIT license.

#include <cstring>
#include <span>
#include <string>

#include "support.h"
#include "v8.h"

using namespace support;

namespace {

v8::MaybeLocal<v8::String> NewUtf8Literal(v8::Isolate* isolate,
                                          const char* literal) {
  return v8::String::NewFromUtf8(isolate, literal,
                                 v8::NewStringType::kInternalized);
}

v8::MaybeLocal<v8::Value> GetProperty(v8::Isolate* isolate,
                                      v8::Local<v8::Context> context,
                                      v8::Local<v8::Object> object,
                                      const char* name) {
  v8::Local<v8::String> key;
  if (!NewUtf8Literal(isolate, name).ToLocal(&key)) {
    return v8::MaybeLocal<v8::Value>();
  }
  return object->Get(context, key);
}

v8::MaybeLocal<v8::WasmModuleObject> RethrowCaughtWasmCompileException(
    v8::TryCatch* try_catch) {
  if (try_catch->HasCaught()) {
    try_catch->ReThrow();
  }
  return v8::MaybeLocal<v8::WasmModuleObject>();
}

v8::MaybeLocal<v8::WasmModuleObject> CompileViaIsolatedPublicConstructor(
    v8::Isolate* isolate, std::span<const uint8_t> wire_bytes,
    bool js_string_builtins, const char* string_constants_module_data,
    size_t string_constants_module_len) {
  bool has_string_constants = string_constants_module_data != nullptr;

  v8::EscapableHandleScope handle_scope(isolate);
  v8::TryCatch try_catch(isolate);
  v8::Local<v8::Context> context = v8::Context::New(isolate);
  v8::Context::Scope context_scope(context);

  v8::Local<v8::Value> webassembly_value;
  if (!GetProperty(isolate, context, context->Global(), "WebAssembly")
           .ToLocal(&webassembly_value) ||
      !webassembly_value->IsObject()) {
    return RethrowCaughtWasmCompileException(&try_catch);
  }

  v8::Local<v8::Value> module_value;
  if (!GetProperty(isolate, context, webassembly_value.As<v8::Object>(),
                   "Module")
           .ToLocal(&module_value) ||
      !module_value->IsFunction()) {
    return RethrowCaughtWasmCompileException(&try_catch);
  }

  v8::Local<v8::ArrayBuffer> buffer = v8::ArrayBuffer::New(
      isolate, wire_bytes.size(),
      v8::BackingStoreInitializationMode::kUninitialized);
  if (wire_bytes.size() != 0) {
    std::memcpy(buffer->Data(), wire_bytes.data(), wire_bytes.size());
  }

  v8::Local<v8::Uint8Array> bytes =
      v8::Uint8Array::New(buffer, 0, wire_bytes.size());
  v8::Local<v8::Object> options = v8::Object::New(isolate);
  if (js_string_builtins) {
    v8::Local<v8::Array> builtins = v8::Array::New(isolate, 1);
    v8::Local<v8::String> js_string;
    v8::Local<v8::String> builtins_key;
    if (!NewUtf8Literal(isolate, "js-string").ToLocal(&js_string) ||
        !NewUtf8Literal(isolate, "builtins").ToLocal(&builtins_key) ||
        !builtins->Set(context, 0, js_string).FromMaybe(false) ||
        !options->Set(context, builtins_key, builtins).FromMaybe(false)) {
      return RethrowCaughtWasmCompileException(&try_catch);
    }
  }

  if (has_string_constants) {
    v8::Local<v8::String> constants_module;
    v8::Local<v8::String> constants_key;
    if (!v8::String::NewFromUtf8(
             isolate, string_constants_module_data, v8::NewStringType::kNormal,
             static_cast<int>(string_constants_module_len))
             .ToLocal(&constants_module) ||
        !NewUtf8Literal(isolate, "importedStringConstants")
             .ToLocal(&constants_key) ||
        !options->Set(context, constants_key, constants_module)
             .FromMaybe(false)) {
      return RethrowCaughtWasmCompileException(&try_catch);
    }
  }

  v8::Local<v8::Value> args[] = {bytes, options};
  v8::Local<v8::Object> module;
  if (!module_value.As<v8::Function>()
           ->NewInstance(context, std::size(args), args)
           .ToLocal(&module) ||
      !module->IsWasmModuleObject()) {
    return RethrowCaughtWasmCompileException(&try_catch);
  }

  return handle_scope.Escape(module.As<v8::WasmModuleObject>());
}

v8::MaybeLocal<v8::WasmModuleObject> CompileWithOptions(
    v8::Isolate* v8_isolate, std::span<const uint8_t> wire_bytes,
    bool js_string_builtins, const char* string_constants_module_data,
    size_t string_constants_module_len) {
#if defined(MOLI_V8_IN_TREE)
  // V8 15.8 accepts a null-terminated module name. Preserve embedded nulls
  // via the JS constructor, which takes a length-delimited V8 string.
  if (!string_constants_module_data ||
      !std::memchr(string_constants_module_data, 0, string_constants_module_len)) {
    v8::WasmModuleObject::CompileOptions options;
    if (js_string_builtins) {
      options.builtins = v8::WasmModuleObject::CompileOptions::Builtins::kJsString;
    }
    std::string module_name;
    if (string_constants_module_data) {
      module_name.assign(string_constants_module_data, string_constants_module_len);
      options.imported_string_constants_module = module_name.c_str();
    }
    return v8::WasmModuleObject::Compile(v8_isolate, wire_bytes, options);
  }
#endif
  // Out-of-tree bridges may use a different C++ standard library than V8.
  // Avoid passing std::span or std::string_view across that ABI boundary.
  return CompileViaIsolatedPublicConstructor(v8_isolate, wire_bytes,
                                             js_string_builtins,
                                             string_constants_module_data,
                                             string_constants_module_len);
}

}  // namespace

extern "C" {

const v8::WasmModuleObject* v8__WasmModuleObject__CompileWithOptions(
    v8::Isolate* isolate, const uint8_t* wire_bytes_data, size_t length,
    bool js_string_builtins, const char* string_constants_module_data,
    size_t string_constants_module_len) {
  std::span<const uint8_t> wire_bytes(wire_bytes_data, length);
  return maybe_local_to_ptr(
      CompileWithOptions(isolate, wire_bytes, js_string_builtins,
                         string_constants_module_data,
                         string_constants_module_len));
}

}  // extern "C"
