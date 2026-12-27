//! Whether the processor knows everything that the speech recognition uses. If it does not, the system ends husub in the
//! middle of its work, without a word to anybody.

use anyhow::{Result, ensure};

/// Fails if the speech recognition cannot run on this computer.
pub fn check() -> Result<()> {
    judge(&instructions())
}

/// Each with its name, whether the speech recognition uses it, and whether the processor knows it.
type Instructions = (&'static str, bool, bool);

fn judge(instructions: &[Instructions]) -> Result<()> {
    let missing = instructions.iter().filter(|&&(_, is_used, is_known)| is_used && !is_known);
    let missing: Vec<_> = missing.map(|&(name, ..)| name).collect();
    ensure!(
        missing.is_empty(),
        "The processor of this computer is too old for this copy of husub. It does not know {}. husub may still work if \
        you build it on this computer, but slowly: {}",
        missing.join(", "),
        env!("CARGO_PKG_REPOSITORY")
    );
    Ok(())
}

/// Those that some processors from 2015 or later still do not know. What the speech recognition uses was decided when it
/// was built, by its settings or by the computer that built it, so it is asked itself.
#[cfg(target_arch = "x86_64")]
fn instructions() -> Vec<Instructions> {
    use std::ffi::c_int;

    // SAFETY: These are from ggml, which does the calculating. Each one takes nothing and only returns 0 or 1.
    unsafe extern "C" {
        safe fn ggml_cpu_has_avx() -> c_int;
        safe fn ggml_cpu_has_avx2() -> c_int;
        safe fn ggml_cpu_has_avx_vnni() -> c_int;
        safe fn ggml_cpu_has_avx512() -> c_int;
        safe fn ggml_cpu_has_avx512_bf16() -> c_int;
        safe fn ggml_cpu_has_avx512_vbmi() -> c_int;
        safe fn ggml_cpu_has_avx512_vnni() -> c_int;
        safe fn ggml_cpu_has_bmi2() -> c_int;
        safe fn ggml_cpu_has_f16c() -> c_int;
        safe fn ggml_cpu_has_fma() -> c_int;
    }
    vec![
        ("AVX", ggml_cpu_has_avx() != 0, is_x86_feature_detected!("avx")),
        ("AVX2", ggml_cpu_has_avx2() != 0, is_x86_feature_detected!("avx2")),
        ("AVX-VNNI", ggml_cpu_has_avx_vnni() != 0, is_x86_feature_detected!("avxvnni")),
        ("AVX-512", ggml_cpu_has_avx512() != 0, is_x86_feature_detected!("avx512f")),
        ("AVX-512 BF16", ggml_cpu_has_avx512_bf16() != 0, is_x86_feature_detected!("avx512bf16")),
        ("AVX-512 VBMI", ggml_cpu_has_avx512_vbmi() != 0, is_x86_feature_detected!("avx512vbmi")),
        ("AVX-512 VNNI", ggml_cpu_has_avx512_vnni() != 0, is_x86_feature_detected!("avx512vnni")),
        ("BMI2", ggml_cpu_has_bmi2() != 0, is_x86_feature_detected!("bmi2")),
        ("F16C", ggml_cpu_has_f16c() != 0, is_x86_feature_detected!("f16c")),
        ("FMA", ggml_cpu_has_fma() != 0, is_x86_feature_detected!("fma")),
    ]
}

/// Everything it uses on other processors has been there from the start.
#[cfg(not(target_arch = "x86_64"))]
fn instructions() -> Vec<Instructions> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_an_old_processor_does_not_know() {
        let old = [("AVX", true, true), ("AVX2", true, false), ("AVX-512", false, false), ("FMA", true, false)];
        let error = judge(&old).unwrap_err().to_string();
        assert!(error.contains("too old") && error.contains("know AVX2, FMA."), "{error}");
    }

    #[test]
    fn only_what_is_used_has_to_be_there() {
        assert!(judge(&[("AVX", true, true), ("AVX2", false, false), ("FMA", false, true)]).is_ok());
    }

    #[test]
    fn this_processor_is_new_enough() {
        check().unwrap();
    }

    /// Nobody would ever hear about an old processor if it did not.
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn the_speech_recognition_says_what_it_uses() {
        let uses_avx2 = instructions().iter().any(|&(name, is_used, _)| name == "AVX2" && is_used);
        assert_eq!(uses_avx2, is_x86_feature_detected!("avx2"));
    }
}
