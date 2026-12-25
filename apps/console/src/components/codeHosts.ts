export const BUILTIN_CODE_HOSTS = {
  github: "github.com",
  gitlab: "gitlab.com",
  bitbucket: "bitbucket.org",
} as const;

export function hostForCodeForge(forge: string): string {
  return Object.hasOwn(BUILTIN_CODE_HOSTS, forge)
    ? BUILTIN_CODE_HOSTS[forge as keyof typeof BUILTIN_CODE_HOSTS]
    : forge.toLowerCase();
}
