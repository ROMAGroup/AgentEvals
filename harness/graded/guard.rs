mod NAME {
    /// Says how a test ended, in a file that only the tests' program has.
    pub struct Ended(pub usize);

    impl Drop for Ended {
        fn drop(&mut self) {
            use ::std::io::Write;
            let how = if ::std::thread::panicking() { "fail" } else { "ok" };
            let file = ::std::env::var_os("GRADED_RESULTS").expect("the grader names it");
            let mut file = ::std::fs::File::options().append(true).open(file).expect("the results file");
            file.write_all(::std::format!("{} {how}\n", self.0).as_bytes()).expect("written");
        }
    }
}
