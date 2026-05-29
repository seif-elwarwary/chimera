use std::sync::Arc;
use crate::Registry;
use crate::duckdb_vtab::QueryParams;
use chimera_backend_traits::ChimeraError;
use arrow::record_batch::RecordBatch;
use arrow::array::{Float32Array, Float64Array, ArrayRef};
use arrow::datatypes::{Schema, Field, DataType};
use sqlparser::dialect::GenericDialect;
use sqlparser::parser::Parser;
use sqlparser::ast::{Statement, SetExpr, Expr, SelectItem, TableWithJoins, TableFactor, BinaryOperator, Value};

pub struct QueryCoordinator {
    pub connection: duckdb::Connection,
    pub registry: Arc<Registry>,
}

impl QueryCoordinator {
    pub fn new(connection: duckdb::Connection, registry: Arc<Registry>) -> Self {
        Self { connection, registry }
    }

    /// Executes a SQL query, automatically offloading to GPU when possible.
    /// Returns the result as a vector of Arrow `RecordBatch`es.
    pub fn query_arrow(&self, sql: &str) -> Result<Vec<RecordBatch>, ChimeraError> {
        if let Some(mut params) = parse_q6_query(sql) {
            // Get row count for length
            let length: usize = self.connection
                .query_row("SELECT count(*) FROM lineitem", [], |row| row.get(0))
                .unwrap_or(0);
            params.length = length;

            // Serialize query parameters
            let json_params = serde_json::to_string(&params)
                .map_err(|e| ChimeraError::InternalError(e.to_string()))?;

            let gpu_sql = format!("SELECT * FROM chimera_query('tpch_q6', '{}')", json_params);
            
            // Try to execute on GPU
            match self.connection.prepare(&gpu_sql) {
                Ok(mut stmt) => {
                    match stmt.query_arrow([]) {
                        Ok(stmt_result) => {
                            let batches: Vec<RecordBatch> = stmt_result.collect();
                            // Standardize the schema to Float64
                            let mut standardized = Vec::with_capacity(batches.len());
                            for b in &batches {
                                standardized.push(cast_to_float64_batch(b)?);
                            }
                            return Ok(standardized);
                        }
                        Err(e) => {
                            log::warn!("GPU query execution failed: {:?}. Falling back to CPU.", e);
                        }
                    }
                }
                Err(e) => {
                    log::warn!("GPU statement preparation failed: {:?}. Falling back to CPU.", e);
                }
            }
            
            // Fallback to CPU and standardize the output
            let mut stmt = self.connection.prepare(sql)
                .map_err(|e| ChimeraError::InternalError(e.to_string()))?;
            let batches: Vec<RecordBatch> = stmt.query_arrow([])
                .map_err(|e| ChimeraError::InternalError(e.to_string()))?
                .collect();
            let mut standardized = Vec::with_capacity(batches.len());
            for b in &batches {
                standardized.push(cast_to_float64_batch(b)?);
            }
            Ok(standardized)
        } else {
            // Non-eligible queries are executed natively on the CPU
            let mut stmt = self.connection.prepare(sql)
                .map_err(|e| ChimeraError::InternalError(e.to_string()))?;
            let batches: Vec<RecordBatch> = stmt.query_arrow([])
                .map_err(|e| ChimeraError::InternalError(e.to_string()))?
                .collect();
            Ok(batches)
        }
    }
}

fn parse_q6_query(sql: &str) -> Option<QueryParams> {
    let dialect = GenericDialect {};
    let ast = Parser::parse_sql(&dialect, sql).ok()?;
    if ast.len() != 1 {
        return None;
    }
    
    let query = match &ast[0] {
        Statement::Query(q) => q,
        _ => return None,
    };
    
    let select = match &*query.body {
        SetExpr::Select(s) => s,
        _ => return None,
    };
    
    // Check projection
    if select.projection.len() != 1 {
        return None;
    }
    if !is_q6_projection(&select.projection[0]) {
        return None;
    }
    
    // Check FROM table
    if !is_lineitem_table(&select.from) {
        return None;
    }
    
    // Extract parameters from WHERE
    let mut params = QueryParams {
        column: None,
        value: None,
        date_start: None,
        date_end: None,
        discount_min: None,
        discount_max: None,
        quantity_limit: None,
        length: 0,
    };
    
    if let Some(selection) = &select.selection {
        parse_where_clause(selection, &mut params).ok()?;
    } else {
        return None; // Q6 requires filters
    }
    
    Some(params)
}

fn get_column_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Identifier(ident) => Some(ident.value.to_lowercase()),
        Expr::CompoundIdentifier(parts) => parts.last().map(|ident| ident.value.to_lowercase()),
        _ => None,
    }
}

fn is_q6_projection(item: &SelectItem) -> bool {
    let expr = match item {
        SelectItem::UnnamedExpr(e) => e,
        SelectItem::ExprWithAlias { expr: e, .. } => e,
        _ => return false,
    };
    
    if let Expr::Function(func) = expr {
        let name = func.name.to_string().to_lowercase();
        if name != "sum" {
            return false;
        }
        
        let args = match &func.args {
            sqlparser::ast::FunctionArguments::List(list) => &list.args,
            _ => return false,
        };
        
        if args.len() != 1 {
            return false;
        }
        
        let arg_expr = match &args[0] {
            sqlparser::ast::FunctionArg::Unnamed(sqlparser::ast::FunctionArgExpr::Expr(e)) => e,
            _ => return false,
        };
        
        if let Expr::BinaryOp { left, op, right } = arg_expr {
            if op != &BinaryOperator::Multiply {
                return false;
            }
            if let (Some(name_l), Some(name_r)) = (get_column_name(&**left), get_column_name(&**right)) {
                return (name_l == "l_extendedprice" && name_r == "l_discount")
                    || (name_l == "l_discount" && name_r == "l_extendedprice");
            }
        }
    }
    
    false
}

fn is_lineitem_table(from: &[TableWithJoins]) -> bool {
    if from.len() != 1 {
        return false;
    }
    if !from[0].joins.is_empty() {
        return false;
    }
    match &from[0].relation {
        TableFactor::Table { name, .. } => {
            let table_name = name.to_string().to_lowercase();
            table_name == "lineitem"
        }
        _ => false,
    }
}

fn parse_where_clause(expr: &Expr, params: &mut QueryParams) -> Result<(), ()> {
    match expr {
        Expr::BinaryOp { left, op, right } => {
            match op {
                BinaryOperator::And => {
                    parse_where_clause(left, params)?;
                    parse_where_clause(right, params)?;
                    Ok(())
                }
                BinaryOperator::Gt | BinaryOperator::GtEq => {
                    if let Some(col) = get_column_name(left) {
                        let val = extract_numeric_value(right)?;
                        update_min_param(params, &col, val, *op == BinaryOperator::GtEq)?;
                        Ok(())
                    } else if let Some(col) = get_column_name(right) {
                        let val = extract_numeric_value(left)?;
                        update_max_param(params, &col, val, *op == BinaryOperator::GtEq)?;
                        Ok(())
                    } else {
                        Err(())
                    }
                }
                BinaryOperator::Lt | BinaryOperator::LtEq => {
                    if let Some(col) = get_column_name(left) {
                        let val = extract_numeric_value(right)?;
                        update_max_param(params, &col, val, *op == BinaryOperator::LtEq)?;
                        Ok(())
                    } else if let Some(col) = get_column_name(right) {
                        let val = extract_numeric_value(left)?;
                        update_min_param(params, &col, val, *op == BinaryOperator::LtEq)?;
                        Ok(())
                    } else {
                        Err(())
                    }
                }
                BinaryOperator::Eq => {
                    if let Some(col) = get_column_name(left) {
                        let val = extract_numeric_value(right)?;
                        update_eq_param(params, &col, val)?;
                        Ok(())
                    } else if let Some(col) = get_column_name(right) {
                        let val = extract_numeric_value(left)?;
                        update_eq_param(params, &col, val)?;
                        Ok(())
                    } else {
                        Err(())
                    }
                }
                _ => Err(()),
            }
        }
        Expr::Between { expr, negated, low, high } => {
            if *negated {
                return Err(());
            }
            if let Some(col) = get_column_name(expr) {
                let val_low = extract_numeric_value(low)?;
                let val_high = extract_numeric_value(high)?;
                update_min_param(params, &col, val_low, true)?;
                update_max_param(params, &col, val_high, true)?;
                Ok(())
            } else {
                Err(())
            }
        }
        Expr::Nested(inner) => {
            parse_where_clause(inner, params)
        }
        _ => Err(()),
    }
}

fn extract_numeric_value(expr: &Expr) -> Result<f64, ()> {
    match expr {
        Expr::Value(val) => match val {
            Value::Number(s, _) => s.parse::<f64>().map_err(|_| ()),
            Value::SingleQuotedString(s) => {
                if let Some(epoch_days) = parse_date_to_epoch_days(s) {
                    Ok(epoch_days as f64)
                } else {
                    s.parse::<f64>().map_err(|_| ())
                }
            }
            _ => Err(()),
        }
        Expr::Cast { expr: cast_expr, .. } => {
            extract_numeric_value(cast_expr)
        }
        Expr::Nested(inner) => {
            extract_numeric_value(inner)
        }
        _ => Err(()),
    }
}

fn parse_date_to_epoch_days(s: &str) -> Option<i32> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year = parts[0].parse::<i32>().ok()?;
    let month = parts[1].parse::<i32>().ok()?;
    let day = parts[2].parse::<i32>().ok()?;
    
    Some(date_to_epoch_days(year, month, day))
}

fn date_to_epoch_days(year: i32, month: i32, day: i32) -> i32 {
    let mut y = year;
    let mut m = month;
    if m <= 2 {
        m += 12;
        y -= 1;
    }
    let eras = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - eras * 400;
    let doy = (153 * (m - 3) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    eras * 146097 + doe - 719468
}

fn update_min_param(params: &mut QueryParams, col: &str, val: f64, inclusive: bool) -> Result<(), ()> {
    match col {
        "l_shipdate" => {
            let mut days = val as i32;
            if !inclusive {
                days += 1;
            }
            params.date_start = Some(days);
            Ok(())
        }
        "l_discount" => {
            let mut d = val as f32;
            if !inclusive {
                d += 0.0001;
            }
            params.discount_min = Some(d);
            Ok(())
        }
        _ => Err(()),
    }
}

fn update_max_param(params: &mut QueryParams, col: &str, val: f64, inclusive: bool) -> Result<(), ()> {
    match col {
        "l_shipdate" => {
            let mut days = val as i32;
            if inclusive {
                days += 1;
            }
            params.date_end = Some(days);
            Ok(())
        }
        "l_discount" => {
            let mut d = val as f32;
            if !inclusive {
                d -= 0.0001;
            }
            params.discount_max = Some(d);
            Ok(())
        }
        "l_quantity" => {
            let q = val as f32;
            if !inclusive {
                params.quantity_limit = Some(q);
            } else {
                params.quantity_limit = Some(q + 0.0001);
            }
            Ok(())
        }
        _ => Err(()),
    }
}

fn update_eq_param(params: &mut QueryParams, col: &str, val: f64) -> Result<(), ()> {
    match col {
        "l_shipdate" => {
            params.date_start = Some(val as i32);
            params.date_end = Some(val as i32 + 1);
            Ok(())
        }
        "l_discount" => {
            params.discount_min = Some(val as f32);
            params.discount_max = Some(val as f32);
            Ok(())
        }
        "l_quantity" => {
            params.quantity_limit = Some(val as f32 + 0.0001);
            Ok(())
        }
        _ => Err(()),
    }
}

fn cast_to_float64_batch(batch: &RecordBatch) -> Result<RecordBatch, ChimeraError> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("sum", DataType::Float64, true)
    ]));
    
    if batch.num_columns() == 0 {
        return RecordBatch::try_new(schema, vec![Arc::new(Float64Array::from(vec![0.0f64]))])
            .map_err(|e| ChimeraError::InternalError(e.to_string()));
    }
    
    let col = batch.column(0);
    let f64_array: ArrayRef = if col.data_type() == &DataType::Float32 {
        let f32_arr = col.as_any().downcast_ref::<Float32Array>()
            .ok_or_else(|| ChimeraError::InternalError("Failed to downcast column to Float32Array".to_string()))?;
        let f64_values: Vec<f64> = f32_arr.values().iter().map(|&x| x as f64).collect();
        Arc::new(Float64Array::from(f64_values))
    } else if col.data_type() == &DataType::Float64 {
        col.clone()
    } else {
        return Err(ChimeraError::InternalError(format!("Unsupported column type: {:?}", col.data_type())));
    };
    
    RecordBatch::try_new(schema, vec![f64_array])
        .map_err(|e| ChimeraError::InternalError(e.to_string()))
}
