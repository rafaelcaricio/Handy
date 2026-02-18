use log::{debug, error};
use std::io::Write;
use std::process::{Command, Stdio};

/// Check if the `claude` CLI is available on the system PATH.
pub async fn is_claude_code_available() -> bool {
    tokio::task::spawn_blocking(|| {
        Command::new("claude")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// Post-process a transcription using the Claude Code CLI.
///
/// Spawns `claude -p` with a system prompt that includes the user's custom
/// vocabulary list. Uses `--max-turns 1` to keep it single-turn (fast) and
/// `--output-format text` for plain text output.
///
/// The `model` parameter maps to Claude Code's `--model` flag
/// (e.g. "sonnet", "opus", "haiku").
pub async fn post_process_transcription(
    transcription: &str,
    custom_words: &[String],
    prompt_template: &str,
    model: &str,
) -> Result<Option<String>, String> {
    // Build the system prompt from the user's prompt template + vocabulary context
    let mut system_prompt = prompt_template.replace("${output}", "").trim().to_string();

    if !custom_words.is_empty() {
        let words_list = custom_words.join(", ");
        system_prompt.push_str(&format!(
            "\n\nCustom vocabulary (use these exact spellings when the transcription contains similar-sounding words): [{}]",
            words_list
        ));
    }

    // The user message is always the raw transcription text.
    // The system prompt provides the instructions for how to process it.
    let user_message = transcription.to_string();
    let model = model.to_string();

    debug!(
        "Claude Code post-processing: model={}, system_prompt_len={}, transcription_len={}",
        model,
        system_prompt.len(),
        user_message.len()
    );

    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("claude");
        cmd.arg("-p")
            .arg("--output-format")
            .arg("text")
            .arg("--max-turns")
            .arg("1")
            .arg("--no-session-persistence");

        if !model.is_empty() {
            cmd.arg("--model").arg(&model);
        }

        cmd.arg("--system-prompt").arg(&system_prompt);

        // Pass the transcription via stdin to avoid shell escaping issues
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn claude CLI: {}", e))?;

        // Write the transcription to stdin
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(user_message.as_bytes())
                .map_err(|e| format!("Failed to write to claude stdin: {}", e))?;
            drop(stdin); // Close stdin to signal EOF
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("Failed to wait for claude CLI: {}", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            error!(
                "Claude Code CLI failed (exit {}): {}",
                output.status, stderr
            );
            return Err(format!(
                "Claude Code CLI exited with {}: {}",
                output.status, stderr
            ));
        }

        let result = String::from_utf8_lossy(&output.stdout).trim().to_string();

        if result.is_empty() {
            debug!("Claude Code returned empty response");
            return Ok(None);
        }

        debug!(
            "Claude Code post-processing succeeded. Output length: {} chars",
            result.len()
        );
        Ok(Some(result))
    })
    .await
    .map_err(|e| format!("Claude Code task panicked: {}", e))?
}
