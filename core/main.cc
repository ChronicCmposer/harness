#include <iostream>

#include "core/hello.h"

int main() {
  std::cout << harness::Greeting("harness") << '\n';
  return 0;
}
