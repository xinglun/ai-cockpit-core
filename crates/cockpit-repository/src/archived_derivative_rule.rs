macro_rules! exact_archived_derivative {
    ($reported_results:expr => $native_results:expr,
     $reported_executions:expr => $native_executions:expr,
     $reported_processes:expr => $native_processes:expr,
     $left:ident, $right:ident => $same:expr) => {
        exact_archived_derivative!(
            { let $left = $reported_results; let $right = $native_results; $same },
            { let $left = $reported_executions; let $right = $native_executions; $same },
            $reported_processes,
            $native_processes
        )
    };
    ($reported_results:expr => $native_results:expr,
     $reported_executions:expr => $native_executions:expr,
     $reported_processes:expr => $native_processes:expr) => {
        exact_archived_derivative!(
            $reported_results => $native_results,
            $reported_executions => $native_executions,
            $reported_processes => $native_processes,
            left, right => left == right
        )
    };
    ($results_match:expr, $executions_match:expr, $reported_processes:expr, $native_processes:expr) => {
        match $reported_processes {
            Some(count) => ($results_match) && ($executions_match) && count == ($native_processes),
            None => false,
        }
    };
}

pub(super) use exact_archived_derivative;

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    #[test]
    fn derivative_requires_exact_ordered_native_results_executions_and_process_count() {
        let native_results = json!([
            {"nodeId":"a","passed":true},
            {"nodeId":"b","passed":true}
        ]);
        let native_executions = json!([
            {"nodeId":"a","processesSpawned":1},
            {"nodeId":"b","processesSpawned":2}
        ]);
        let allowed = |results: &Value, executions: &Value, count: Option<usize>| {
            super::exact_archived_derivative!(
                results => &native_results,
                executions => &native_executions,
                count => 3usize
            )
        };
        assert!(allowed(&native_results, &native_executions, Some(3)));
        assert!(!allowed(&native_results, &native_executions, Some(2)));
        assert!(!allowed(&native_results, &native_executions, None));
        let mut changed = native_results.clone();
        changed[0]["passed"] = json!(false);
        assert!(!allowed(&changed, &native_executions, Some(3)));
        changed = native_results.clone();
        changed.as_array_mut().unwrap().reverse();
        assert!(!allowed(&changed, &native_executions, Some(3)));
        changed = native_results.clone();
        assert!(changed.as_array_mut().unwrap().pop().is_some());
        assert!(!allowed(&changed, &native_executions, Some(3)));
        changed = native_results.clone();
        changed
            .as_array_mut()
            .unwrap()
            .push(native_results[0].clone());
        assert!(!allowed(&changed, &native_executions, Some(3)));
        changed = native_executions.clone();
        changed[1]["processesSpawned"] = json!(1);
        assert!(!allowed(&native_results, &changed, Some(3)));
        changed = native_executions.clone();
        changed.as_array_mut().unwrap().reverse();
        assert!(!allowed(&native_results, &changed, Some(3)));
    }
}
