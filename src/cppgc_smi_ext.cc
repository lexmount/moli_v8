// Copyright 2027 the Moli authors. MIT license.

#include "support.h"

struct UnwrappedSmi {
  void* object;
  int32_t field;
};

namespace {
using I = v8::internal::Internals;
using V = v8::internal::ValueHelper;

// Keep globals and unfamiliar layouts on the public API. Only use the
// header and instance range exported by the matching V8 headers.
bool IsOrdinaryApiObject(v8::Local<v8::Object> target) {
#ifdef V8_ENABLE_CHECKS
  return false;
#else
  auto type = I::GetInstanceType(V::ValueAsAddress(*target));
  return type >= I::kFirstJSApiObjectType && type <= I::kLastJSApiObjectType;
#endif
}
}  // namespace

extern "C" bool v8__Object__WrapWithSmi(v8::Isolate* isolate,
                                        const v8::Object& wrapper,
                                        RustObj* value, uint16_t tag_value,
                                        int32_t field) {
  auto target = support::ptr_to_local(&wrapper);
  if ((!IsOrdinaryApiObject(target) && !target->IsApiWrapper()) ||
      target->InternalFieldCount() < 1 ||
      field < v8::internal::kSmiMinValue || field > v8::internal::kSmiMaxValue) {
    return false;
  }
  target->SetInternalField(0, v8::Integer::New(isolate, field));
  v8::Object::Wrap(isolate, target, value,
                   static_cast<v8::CppHeapPointerTag>(tag_value));
  return true;
}

extern "C" UnwrappedSmi v8__Object__UnwrapWithSmi(
    v8::Isolate* isolate, const v8::Object& wrapper, uint16_t tag_value) {
  auto target = support::ptr_to_local(&wrapper);
  bool ordinary = IsOrdinaryApiObject(target);
  if (!ordinary &&
      (!target->IsApiWrapper() || target->InternalFieldCount() < 1)) {
    return {nullptr, 0};
  }
  auto tag = static_cast<v8::CppHeapPointerTag>(tag_value);
  auto range = v8::CppHeapPointerTagRange(tag, tag);
  void* pointer = v8::Object::Unwrap(isolate, target, range);
  if (!pointer) return {nullptr, 0};

  v8::internal::Address field;
#ifndef V8_ENABLE_CHECKS
  if (ordinary) {
    // Only populated slots are read. WrapWithSmi established the field
    // count before publishing the pointer. No allocation or handle needed.
    field = I::ReadTaggedSignedField(
        V::ValueAsAddress(*target), I::kJSAPIObjectWithEmbedderSlotsHeaderSize);
  } else
#endif
  {
    field = V::ValueAsAddress(*target->GetInternalField(0));
  }
  if (I::HasHeapObjectTag(field)) return {nullptr, 0};
  return {pointer, I::SmiValue(field)};
}
