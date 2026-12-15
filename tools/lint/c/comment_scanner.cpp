#include "comment_scanner.h"

#include "clang/Basic/LangOptions.h"
#include "clang/Basic/LangStandard.h"
#include "clang/Basic/SourceLocation.h"
#include "clang/Basic/TokenKinds.h"
#include "clang/Lex/Lexer.h"
#include "clang/Lex/Token.h"

#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>

static void set_error(char **error_message, const std::string &value) {
  char *copy = static_cast<char *>(std::malloc(value.size() + 1));
  if (copy != nullptr) {
    std::memcpy(copy, value.c_str(), value.size() + 1);
  }
  *error_message = copy;
}

static void configure_c23_lang_options(clang::LangOptions &options) {
  const clang::LangStandard &standard =
      clang::LangStandard::getLangStandardForKind(
          clang::LangStandard::lang_c23);
  options.LangStd = clang::LangStandard::lang_c23;
  options.LineComment = standard.hasLineComments();
  options.C99 = standard.isC99();
  options.C11 = standard.isC11();
  options.C17 = standard.isC17();
  options.C23 = standard.isC23();
  options.C2y = standard.isC2y();
  options.CPlusPlus = standard.isCPlusPlus();
  options.CPlusPlus11 = standard.isCPlusPlus11();
  options.CPlusPlus14 = standard.isCPlusPlus14();
  options.CPlusPlus17 = standard.isCPlusPlus17();
  options.CPlusPlus20 = standard.isCPlusPlus20();
  options.CPlusPlus23 = standard.isCPlusPlus23();
  options.CPlusPlus26 = standard.isCPlusPlus26();
  options.CPlusPlus29 = standard.isCPlusPlus29();
  options.GNUMode = standard.isGNUMode();
  options.GNUCVersion = 0;
  options.HexFloats = standard.hasHexFloats();
  options.WChar = standard.isCPlusPlus();
  options.Digraphs = standard.hasDigraphs();
  options.RawStringLiterals = standard.hasRawStringLiterals();
  options.AllowLiteralDigitSeparator = standard.allowLiteralDigitSeparator();
  options.NamedLoops = standard.isC2y();
}

static bool read_source(const char *path, std::string &contents,
                        char **error_message) {
  std::FILE *file = std::fopen(path, "rb");
  if (file == nullptr) {
    set_error(error_message,
              "read " + std::string(path) + ": " + std::strerror(errno));
    return false;
  }
  if (std::fseek(file, 0, SEEK_END) != 0) {
    int saved = errno;
    std::fclose(file);
    set_error(error_message,
              "read " + std::string(path) + ": " + std::strerror(saved));
    return false;
  }
  long size = std::ftell(file);
  if (size < 0) {
    int saved = errno;
    std::fclose(file);
    set_error(error_message,
              "read " + std::string(path) + ": " + std::strerror(saved));
    return false;
  }
  if (std::fseek(file, 0, SEEK_SET) != 0) {
    int saved = errno;
    std::fclose(file);
    set_error(error_message,
              "read " + std::string(path) + ": " + std::strerror(saved));
    return false;
  }
  contents.resize(static_cast<size_t>(size));
  size_t offset = 0;
  while (offset < contents.size()) {
    size_t count =
        std::fread(&contents[offset], 1, contents.size() - offset, file);
    if (count == 0) {
      if (std::ferror(file)) {
        int saved = errno;
        std::fclose(file);
        set_error(error_message,
                  "read " + std::string(path) + ": " + std::strerror(saved));
        return false;
      }
      break;
    }
    offset += count;
  }
  std::fclose(file);
  contents.resize(offset);
  return true;
}

static bool unknown_token_is_block_comment(const std::string &contents,
                                           unsigned offset,
                                           const clang::Token &token) {
  unsigned length = token.getLength();
  return length >= 2 && offset + 2 <= contents.size() &&
         contents[offset] == '/' && contents[offset + 1] == '*';
}

static void line_and_column(const std::string &contents, unsigned offset,
                            unsigned *line, unsigned *column) {
  unsigned current_line = 1;
  unsigned current_column = 1;
  unsigned limit = offset < contents.size() ? offset : contents.size();
  for (unsigned i = 0; i < limit; ++i) {
    if (contents[i] == '\n') {
      current_line++;
      current_column = 1;
    } else {
      current_column++;
    }
  }
  *line = current_line;
  *column = current_column;
}

extern "C" int find_first_comment(const char *path, unsigned *line,
                                  unsigned *column, char **error_message) {
  *line = 0;
  *column = 0;
  *error_message = nullptr;

  std::string contents;
  if (!read_source(path, contents, error_message)) {
    return 2;
  }

  clang::LangOptions lang_options;
  configure_c23_lang_options(lang_options);

  const char *data = contents.data();
  const char *end = data + contents.size();
  clang::SourceLocation file_location =
      clang::SourceLocation::getFromRawEncoding(1);
  clang::Lexer lexer(file_location, lang_options, data, data, end);
  lexer.SetKeepWhitespaceMode(true);

  clang::Token token;
  while (true) {
    lexer.LexFromRawLexer(token);
    if (token.is(clang::tok::eof)) {
      break;
    }
    clang::SourceLocation location = token.getLocation();
    unsigned offset = location.getRawEncoding() - 1;
    bool is_comment = token.is(clang::tok::comment);
    if (!is_comment && token.is(clang::tok::unknown)) {
      is_comment = unknown_token_is_block_comment(contents, offset, token);
    }
    if (is_comment) {
      line_and_column(contents, offset, line, column);
      return 1;
    }
  }
  return 0;
}
