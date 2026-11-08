use super::vwi;

pub fn records<'a>(
    text: &'a str,
    pages: &'a [(usize, usize)],
) -> impl Iterator<Item = Vec<u8>> + 'a {
    text.as_bytes()
        .chunks(4096)
        .enumerate()
        .map(move |(number, chunk)| {
            let mut record = chunk.to_vec();
            // generated markup is ascii so no utf8 overlap is needed
            record.push(0);
            let start = number * 4096;
            let end = start + 4096;
            let first = pages.partition_point(|&(offset, length)| offset + length <= start);
            let last = pages.partition_point(|&(offset, _)| offset < end);
            let tbs_start = record.len();
            if first < last {
                let &(offset, length) = &pages[last - 1];
                let spans = offset < start && offset + length > end;
                let count = last - first;
                let flags = 2 | u32::from(spans) | if count > 1 { 4 } else { 0 };
                vwi(&mut record, ((first as u32) << 3) | flags);
                vwi(&mut record, 8);
                if count > 1 {
                    record.push(count as u8);
                }
                if spans {
                    vwi(&mut record, 0);
                }
            }
            // these flat comic navigation trailers always fit in one size byte
            record.push(0x80 | (record.len() - tbs_start + 1) as u8);
            record
        })
}
