use crate::process::{describe_streams, run_bounded, status_suffix};
use deploy_api::{register_check, DeployContext, Logger};
use std::path::PathBuf;
use std::time::Duration;

pub const OPENCODE_IMAGE: &str = "harness/opencode:latest";
pub const PLAYWRIGHT_IMAGE: &str = "harness/playwright:latest";
pub const REQUIRED_IMAGES: [&str; 2] = [OPENCODE_IMAGE, PLAYWRIGHT_IMAGE];
pub const DEFAULT_LIST_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_SMOKE_TIMEOUT: Duration = Duration::from_secs(120);

pub const SMOKE_SCRIPT: &str = "(async () => {
  const { chromium } = await import('/opt/playwright/node_modules/playwright/index.mjs');
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage();
    await page.setContent('<title>playwright-smoke</title>');
    const title = await page.title();
    if (title !== 'playwright-smoke') throw new Error('unexpected page title: ' + title);
    console.log('PLAYWRIGHT_SMOKE_OK');
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error && error.message ? error.message : error);
  process.exit(1);
});
";

#[derive(Clone, Debug)]
pub struct Preflight {
    pub ctr: PathBuf,
    pub list_timeout: Duration,
    pub smoke_timeout: Duration,
}

impl Preflight {
    pub fn new(ctr: impl Into<PathBuf>) -> Self {
        Self {
            ctr: ctr.into(),
            list_timeout: DEFAULT_LIST_TIMEOUT,
            smoke_timeout: DEFAULT_SMOKE_TIMEOUT,
        }
    }

    pub fn run(&self) -> Result<(), String> {
        let list = run_bounded(
            &self.ctr,
            &[
                "images".to_string(),
                "ls".to_string(),
                "-q".to_string(),
            ],
            self.list_timeout,
        )
        .map_err(|error| {
            format!(
                "could not list containerd images with `ctr images ls -q`: {error}; \
                 ensure containerd is running and the ctr CLI is usable"
            )
        })?;
        if !list.success() {
            return Err(format!(
                "`ctr images ls -q` failed{}: {}; \
                 ensure containerd is running and the ctr CLI can reach it",
                status_suffix(list.code),
                describe_streams(&list)
            ));
        }

        let present = parse_image_list(&list.stdout);
        let missing = missing_images(&present);
        if !missing.is_empty() {
            return Err(missing_images_message(&missing));
        }

        let name = smoke_container_name();
        let mut args = vec!["run".to_string()];
        args.extend(smoke_arguments(&name));
        let result = run_bounded(&self.ctr, &args, self.smoke_timeout).map_err(|error| {
            format!(
                "Playwright browser smoke test failed to run: {error}; \
                 the required image tags were present after deploy image import. \
                 Verify with `ctr images ls -q`, inspect the `images` check output/errors, and retry"
            )
        })?;
        if !result.success() {
            return Err(format!(
                "Playwright browser smoke test failed{}: {}; \
                 the loaded `{PLAYWRIGHT_IMAGE}` image could not launch a headless Chromium page. \
                 Verify the imported image with `ctr images ls -q`, inspect the `images` check output/errors, and retry",
                status_suffix(result.code),
                describe_streams(&result)
            ));
        }
        if !result.stdout.contains("PLAYWRIGHT_SMOKE_OK") {
            return Err(format!(
                "Playwright browser smoke test did not report PLAYWRIGHT_SMOKE_OK: {}; \
                 the loaded `{PLAYWRIGHT_IMAGE}` image did not complete the headless browser check. \
                 Verify the imported image with `ctr images ls -q`, inspect the `images` check output/errors, and retry",
                describe_streams(&result)
            ));
        }
        Ok(())
    }
}

pub fn parse_image_list(output: &str) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn missing_images(present: &[String]) -> Vec<&'static str> {
    REQUIRED_IMAGES
        .iter()
        .copied()
        .filter(|required| !present.iter().any(|tag| tag == required))
        .collect()
}

pub fn missing_images_message(missing: &[&str]) -> String {
    format!(
        "missing required container image tag(s) after deploy image import: {}; \
         deploy imports `opencode-container.tar` and `playwright-container.tar` before `playwright` runs. \
         Verify with `ctr images ls -q` and inspect the `images` check output/errors for import failures",
        missing.join(", ")
    )
}

pub fn smoke_container_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("harness-playwright-smoke-{}-{nanos}", std::process::id())
}

pub fn smoke_arguments(container_name: &str) -> Vec<String> {
    vec![
        "--rm".to_string(),
        "--net-host".to_string(),
        PLAYWRIGHT_IMAGE.to_string(),
        container_name.to_string(),
        "/bin/bun".to_string(),
        "-e".to_string(),
        SMOKE_SCRIPT.to_string(),
    ]
}

pub fn check_playwright(_context: &DeployContext, _logger: &Logger) -> Result<(), String> {
    Preflight::new("ctr").run()
}

register_check!("playwright", check_playwright);

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "harness-playwright-check-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_shim(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("ctr-shim");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn preflight(shim: &Path) -> Preflight {
        let mut preflight = Preflight::new(shim);
        preflight.list_timeout = Duration::from_secs(5);
        preflight.smoke_timeout = Duration::from_secs(5);
        preflight
    }

    #[test]
    fn parses_image_list_and_reports_missing_tags() {
        let present = parse_image_list(
            "harness/opencode:latest\n\n  harness/playwright:latest  \nsha256:abc\n",
        );
        assert_eq!(
            present,
            vec![
                "harness/opencode:latest".to_string(),
                "harness/playwright:latest".to_string(),
                "sha256:abc".to_string()
            ]
        );
        assert!(missing_images(&present).is_empty());

        let only_opencode = parse_image_list("harness/opencode:latest\n");
        assert_eq!(missing_images(&only_opencode), vec![PLAYWRIGHT_IMAGE]);

        let missing_message = missing_images_message(&[PLAYWRIGHT_IMAGE]);
        assert!(missing_message.contains("missing required container image tag(s)"));
        assert!(missing_message.contains(PLAYWRIGHT_IMAGE));
        assert!(missing_message.contains("after deploy image import"));
        assert!(missing_message.contains("`images` check output/errors"));
        assert!(missing_message.contains("ctr images ls -q"));
        assert!(!missing_message.contains("ctr images import"));
    }

    #[test]
    fn smoke_arguments_target_the_playwright_image() {
        let args = smoke_arguments("harness-playwright-smoke-test");
        assert_eq!(args[0], "--rm");
        assert_eq!(args[1], "--net-host");
        assert_eq!(args[2], PLAYWRIGHT_IMAGE);
        assert_eq!(args[3], "harness-playwright-smoke-test");
        assert_eq!(args[4], "/bin/bun");
        assert_eq!(args[5], "-e");
        assert!(args[6].contains("/opt/playwright/node_modules/playwright/index.mjs"));
        assert!(args[6].contains("chromium.launch"));
        assert!(args[6].contains("PLAYWRIGHT_SMOKE_OK"));
        assert_ne!(
            smoke_container_name(),
            "harness-playwright-smoke-static"
        );
    }

    #[test]
    fn lists_images_and_runs_bounded_smoke_test() {
        let dir = temp_dir("success");
        let args_file = dir.join("args");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = images ]; then\n\
                   printf 'harness/opencode:latest\\nharness/playwright:latest\\n'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$1\" = run ]; then\n\
                   printf '%s\\n' \"$@\" > '{}'\n\
                   printf 'PLAYWRIGHT_SMOKE_OK\\n'\n\
                   exit 0\n\
                 fi\n\
                 exit 1\n",
                args_file.display()
            ),
        );
        preflight(&shim).run().unwrap();
        let recorded = std::fs::read_to_string(&args_file).unwrap();
        let args: Vec<String> = recorded.lines().map(str::to_string).collect();
        assert_eq!(args[0], "run");
        assert_eq!(args[1], "--rm");
        assert_eq!(args[2], "--net-host");
        assert_eq!(args[3], PLAYWRIGHT_IMAGE);
        assert!(args[4].starts_with("harness-playwright-smoke-"));
        assert_eq!(args[5], "/bin/bun");
        assert_eq!(args[6], "-e");
        assert!(recorded.contains("PLAYWRIGHT_SMOKE_OK"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_missing_tags_distinctly_and_skips_smoke() {
        let dir = temp_dir("missing");
        let run_marker = dir.join("ran-smoke");
        let shim = write_shim(
            &dir,
            &format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = images ]; then\n\
                   printf 'harness/opencode:latest\\n'\n\
                   exit 0\n\
                 fi\n\
                 touch '{}'\n\
                 exit 0\n",
                run_marker.display()
            ),
        );
        let error = preflight(&shim).run().unwrap_err();
        assert!(error.contains("missing required container image tag(s)"), "{error}");
        assert!(error.contains(PLAYWRIGHT_IMAGE), "{error}");
        assert!(error.contains("after deploy image import"), "{error}");
        assert!(error.contains("`images` check output/errors"), "{error}");
        assert!(error.contains("ctr images ls -q"), "{error}");
        assert!(!error.contains("ctr images import"), "{error}");
        assert!(!error.contains("smoke test failed"), "{error}");
        assert!(!run_marker.exists(), "smoke test ran despite missing image tag");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_browser_smoke_failure_with_remediation() {
        let dir = temp_dir("browserfail");
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ]; then\n\
               printf 'harness/opencode:latest\\nharness/playwright:latest\\n'\n\
               exit 0\n\
             fi\n\
             echo 'chromium launch exploded' >&2\n\
             exit 7\n",
        );
        let error = preflight(&shim).run().unwrap_err();
        assert!(error.contains("Playwright browser smoke test failed"), "{error}");
        assert!(error.contains("exit status 7"), "{error}");
        assert!(error.contains("chromium launch exploded"), "{error}");
        assert!(error.contains("`images` check output/errors"), "{error}");
        assert!(error.contains("ctr images ls -q"), "{error}");
        assert!(!error.contains("ctr images import"), "{error}");
        assert!(!error.contains("missing required container image tag"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_list_failure_and_smoke_timeout() {
        let dir = temp_dir("listfail");
        let shim = write_shim(
            &dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ]; then\n\
               echo 'cannot connect to containerd' >&2\n\
               exit 1\n\
             fi\n\
             exit 0\n",
        );
        let error = preflight(&shim).run().unwrap_err();
        assert!(error.contains("`ctr images ls -q` failed"), "{error}");
        assert!(error.contains("cannot connect to containerd"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);

        let timeout_dir = temp_dir("timeout");
        let timeout_shim = write_shim(
            &timeout_dir,
            "#!/bin/sh\n\
             if [ \"$1\" = images ]; then\n\
               printf 'harness/opencode:latest\\nharness/playwright:latest\\n'\n\
               exit 0\n\
             fi\n\
             exec sleep 5\n",
        );
        let mut timed = preflight(&timeout_shim);
        timed.smoke_timeout = Duration::from_millis(200);
        let error = timed.run().unwrap_err();
        assert!(error.contains("Playwright browser smoke test failed"), "{error}");
        assert!(error.contains("timed out"), "{error}");
        assert!(error.contains("`images` check output/errors"), "{error}");
        assert!(!error.contains("ctr images import"), "{error}");
        let _ = std::fs::remove_dir_all(&timeout_dir);
    }

    #[test]
    fn reports_missing_ctr_binary() {
        let dir = temp_dir("noctr");
        let missing = dir.join("does-not-exist/ctr");
        let error = preflight(&missing).run().unwrap_err();
        assert!(error.contains("could not list containerd images"), "{error}");
        assert!(error.contains("spawn"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
