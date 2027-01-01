export function validTitle(title) {
  return /^(build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test)(\([a-z0-9][a-z0-9._/-]*\))?!?: \S[^\r\n]*$/u.test(title);
}

if (import.meta.main && !validTitle(process.env.PR_TITLE ?? "")) {
  console.error("Use a Conventional Commit title such as fix(macos): restore input, or feat!: change format");
  process.exitCode = 1;
}
