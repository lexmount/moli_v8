// Copyright 2027 the Moli authors. MIT license.

#include "support.h"
#include "v8-template.h"

extern "C" bool v8__FunctionTemplate__HasObjectInstance(
    const v8::FunctionTemplate& self, const v8::Object& object) {
  auto templ = support::ptr_to_local(&self);
  auto value = support::ptr_to_local(&object);
  // An exact API object proves membership. Special wrappers and inherited
  // templates still need V8's general check.
  return templ->IsLeafTemplateForApiObject(value) || templ->HasInstance(value);
}
