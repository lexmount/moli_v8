// Copyright 2026 the Moli authors. MIT license.

#include "support.h"
#include "v8-message.h"
#include "v8-debug.h"

using namespace support;

#if defined(MOLI_V8_CURRENT_SCRIPT_DATA)
// The prebuilt library and local C++ library may name the span differently.
// Keep the prototype from the pinned V8 headers, including the return type.
using ScriptFrames = std::span<v8::StackTrace::ScriptData>;
static_assert(std::is_trivially_copyable_v<ScriptFrames>);
static_assert(sizeof(ScriptFrames) == sizeof(void*) + sizeof(size_t));
extern decltype(v8::StackTrace::CurrentScriptData) ReadScriptData
    __asm__(MOLI_V8_CURRENT_SCRIPT_DATA);
#endif

extern "C" {

const v8::Context* v8__StackTrace__CurrentScriptContext(v8::Isolate* isolate) {
  v8::StackTrace::ScriptData frame[1];
#if defined(MOLI_V8_CURRENT_SCRIPT_DATA)
  const auto result = ReadScriptData(isolate, frame);
#else
  const auto result = v8::StackTrace::CurrentScriptData(isolate, frame);
#endif
  return result.empty() ? nullptr : local_to_ptr(frame[0].context);
}

const v8::Data* v8__Message__GetHostDefinedOptions(const v8::Message& self) {
  return local_to_ptr(self.GetScriptOrigin().GetHostDefinedOptions());
}

}  // extern "C"
