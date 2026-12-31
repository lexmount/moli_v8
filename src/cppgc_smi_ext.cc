// Copyright 2027 the Moli authors. MIT license.

#include "support.h"

struct UnwrappedSmi {
  void* object;
  int32_t field;
};

extern "C" UnwrappedSmi v8__Object__UnwrapWithSmi(
    v8::Isolate* isolate, const v8::Object& wrapper, uint16_t tag_value) {
  using I = v8::internal::Internals;
  using V = v8::internal::ValueHelper;
  auto target = support::ptr_to_local(&wrapper);
  if (!target->IsApiWrapper() || target->InternalFieldCount() < 1) {
    return {nullptr, 0};
  }

  v8::internal::Address field;
#ifndef V8_ENABLE_CHECKS
  // Match Object::GetInternalField(0) in v8-object.h. Only the tagged
  // payload is needed and a Smi requires neither decompression nor a handle.
  auto object = V::ValueAsAddress(*target);
  if (I::CanHaveInternalField(I::GetInstanceType(object))) {
    field = I::ReadTaggedSignedField(
        object, I::kJSAPIObjectWithEmbedderSlotsHeaderSize);
  } else
#endif
  {
    field = V::ValueAsAddress(*target->GetInternalField(0));
  }
  if (I::HasHeapObjectTag(field)) return {nullptr, 0};

  auto tag = static_cast<v8::CppHeapPointerTag>(tag_value);
  auto range = v8::CppHeapPointerTagRange(tag, tag);
  return {v8::Object::Unwrap(isolate, target, range), I::SmiValue(field)};
}
