#include "core/hello.h"

namespace harness {

std::string Greeting(const std::string& name) {
  if (name.empty()) {
    return "Hello, world!";
  }
  return "Hello, " + name + "!";
}

}  // namespace harness
