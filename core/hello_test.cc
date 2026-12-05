#include "core/hello.h"

#include <iostream>
#include <string>

namespace {

bool ExpectEqual(const std::string& actual, const std::string& expected) {
  if (actual == expected) {
    return true;
  }
  std::cerr << "expected: " << expected << "\nactual:   " << actual << "\n";
  return false;
}

}  // namespace

int main() {
  if (!ExpectEqual(harness::Greeting(""), "Hello, world!")) {
    return 1;
  }
  if (!ExpectEqual(harness::Greeting("Bazel"), "Hello, Bazel!")) {
    return 1;
  }

  std::cout << "core/hello_test passed\n";
  return 0;
}
