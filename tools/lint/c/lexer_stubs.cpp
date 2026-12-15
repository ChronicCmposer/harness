#include "clang/Basic/Diagnostic.h"
#include "clang/Basic/DiagnosticIDs.h"
#include "clang/Basic/LangOptions.h"
#include "clang/Basic/SourceLocation.h"
#include "clang/Basic/SourceManager.h"
#include "clang/Lex/LiteralSupport.h"
#include "clang/Lex/Preprocessor.h"
#include "clang/Lex/Token.h"
#include "llvm/ADT/StringRef.h"
#include "llvm/Support/ErrorHandling.h"
#include "llvm/Support/Process.h"
#include "llvm/Support/raw_ostream.h"

#include <cstdlib>

namespace clang {

DiagnosticBuilder::DiagnosticBuilder(DiagnosticsEngine *DiagObj,
                                     SourceLocation DiagLoc, unsigned DiagID)
    : DiagObj(DiagObj), DiagLoc(DiagLoc), DiagID(DiagID) {}

diag::Severity
DiagnosticIDs::getDiagnosticSeverity(unsigned DiagID, SourceLocation Loc,
                                     const DiagnosticsEngine &Diag) const {
  (void)DiagID;
  (void)Loc;
  (void)Diag;
  return diag::Severity::Ignored;
}

bool DiagnosticsEngine::EmitDiagnostic(const DiagnosticBuilder &DB,
                                       bool Force) {
  (void)DB;
  (void)Force;
  return false;
}

void Preprocessor::CodeCompleteIncludedFile(llvm::StringRef Dir,
                                            bool IsAngled) {
  (void)Dir;
  (void)IsAngled;
  std::abort();
}

void Preprocessor::CodeCompleteNaturalLanguage() { std::abort(); }

void Preprocessor::CreateString(llvm::StringRef Str, Token &Tok,
                                SourceLocation ExpansionLocStart,
                                SourceLocation ExpansionLocEnd) {
  (void)Str;
  (void)Tok;
  (void)ExpansionLocStart;
  (void)ExpansionLocEnd;
  std::abort();
}

bool Preprocessor::HandleComment(Token &result, SourceRange Comment) {
  (void)result;
  (void)Comment;
  std::abort();
}

void Preprocessor::HandleDirective(Token &Result) {
  (void)Result;
  std::abort();
}

bool Preprocessor::HandleEndOfFile(Token &Result, bool isEndOfMacro) {
  (void)Result;
  (void)isEndOfMacro;
  std::abort();
}

bool Preprocessor::HandleIdentifier(Token &Identifier) {
  (void)Identifier;
  std::abort();
}

bool Preprocessor::isInPrimaryFile() const { std::abort(); }

IdentifierInfo *Preprocessor::LookUpIdentifierInfo(Token &Identifier) const {
  (void)Identifier;
  std::abort();
}

SourceLocation SourceManager::createExpansionLoc(
    SourceLocation SpellingLoc, SourceLocation ExpansionLocStart,
    SourceLocation ExpansionLocEnd, unsigned Length,
    bool ExpansionIsTokenRange, int LoadedID,
    SourceLocation::UIntTy LoadedOffset) {
  (void)SpellingLoc;
  (void)ExpansionLocStart;
  (void)ExpansionLocEnd;
  (void)Length;
  (void)ExpansionIsTokenRange;
  (void)LoadedID;
  (void)LoadedOffset;
  std::abort();
}

const char *SourceManager::getCharacterData(SourceLocation SL,
                                            bool *Invalid) const {
  (void)SL;
  if (Invalid != nullptr) {
    *Invalid = true;
  }
  return nullptr;
}

CharSourceRange
SourceManager::getImmediateExpansionRange(SourceLocation Loc) const {
  (void)Loc;
  std::abort();
}

SourceLocation
SourceManager::getSpellingLocSlowCase(SourceLocation Loc) const {
  return Loc;
}

bool StringLiteralParser::isValidUDSuffix(const LangOptions &LangOpts,
                                          llvm::StringRef Suffix) {
  (void)LangOpts;
  (void)Suffix;
  return false;
}

}

namespace llvm {

[[noreturn]] void report_fatal_error(const char *reason, bool gen_crash_diag) {
  (void)reason;
  (void)gen_crash_diag;
  std::abort();
}

[[noreturn]] void report_fatal_error(const Twine &reason,
                                    bool gen_crash_diag) {
  (void)reason;
  (void)gen_crash_diag;
  std::abort();
}

[[noreturn]] void report_bad_alloc_error(const char *Reason,
                                         bool GenCrashDiag) {
  (void)Reason;
  (void)GenCrashDiag;
  std::abort();
}

[[noreturn]] void llvm_unreachable_internal(const char *msg, const char *file,
                                            unsigned line) {
  (void)msg;
  (void)file;
  (void)line;
  std::abort();
}

namespace sys {

bool Process::ColorNeedsFlush() { return false; }

const char *Process::OutputColor(char c, bool bold, bool bg) {
  (void)c;
  (void)bold;
  (void)bg;
  return "";
}

const char *Process::OutputBold(bool bg) {
  (void)bg;
  return "";
}

const char *Process::OutputReverse() { return ""; }

const char *Process::ResetColor() { return ""; }

}

}
