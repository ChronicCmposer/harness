use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use crate::cancel::CancellationToken;
use crate::error::AgentError;
use crate::tools::ToolRegistry;
use crate::types::ToolResult;

pub(crate) struct ParallelJob {
    pub call_index: usize,
    pub name: String,
    pub arguments: String,
}

impl ParallelJob {
    pub fn new(
        call_index: usize,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            call_index,
            name: name.into(),
            arguments: arguments.into(),
        }
    }
}

pub(crate) fn execute_tool_guarded(
    registry: &ToolRegistry,
    name: &str,
    arguments: &str,
    cancellation: &CancellationToken,
) -> ToolResult {
    match catch_unwind(AssertUnwindSafe(|| {
        registry.execute_raw_cancellable(name, arguments, cancellation)
    })) {
        Ok(result) => result,
        Err(_) => ToolResult::error(format!("{name}: tool execution panicked")),
    }
}

pub(crate) fn execute_parallel_jobs<F>(
    registry: &ToolRegistry,
    jobs: &[ParallelJob],
    max_parallel_tools: usize,
    cancellation: &CancellationToken,
    on_completion: &mut F,
) -> Result<(), AgentError>
where
    F: FnMut(usize, ToolResult) -> Result<(), AgentError>,
{
    if jobs.is_empty() {
        return Ok(());
    }
    if cancellation.is_cancelled() {
        return Err(AgentError::cancelled());
    }
    let worker_count = jobs.len().min(max_parallel_tools.max(1));
    let next_job = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    thread::scope(|scope| -> Result<(), AgentError> {
        let (sender, receiver) = mpsc::channel::<(usize, ToolResult)>();
        for _ in 0..worker_count {
            let worker_sender = sender.clone();
            let worker_cancellation = cancellation.clone();
            let worker_registry = registry;
            let worker_jobs = jobs;
            let worker_next_job = &next_job;
            let worker_stopped = &stopped;
            scope.spawn(move || {
                loop {
                    if worker_cancellation.is_cancelled()
                        || worker_stopped.load(Ordering::Acquire)
                    {
                        break;
                    }
                    let job_index = worker_next_job.fetch_add(1, Ordering::SeqCst);
                    let Some(job) = worker_jobs.get(job_index) else {
                        break;
                    };
                    if worker_cancellation.is_cancelled()
                        || worker_stopped.load(Ordering::Acquire)
                    {
                        break;
                    }
                    let result = execute_tool_guarded(
                        worker_registry,
                        &job.name,
                        &job.arguments,
                        &worker_cancellation,
                    );
                    if worker_cancellation.is_cancelled() {
                        break;
                    }
                    if worker_sender.send((job.call_index, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        for (call_index, result) in receiver {
            if cancellation.is_cancelled() {
                stopped.store(true, Ordering::Release);
                return Err(AgentError::cancelled());
            }
            if let Err(error) = on_completion(call_index, result) {
                stopped.store(true, Ordering::Release);
                return Err(error);
            }
        }
        if cancellation.is_cancelled() {
            return Err(AgentError::cancelled());
        }
        Ok(())
    })
}
