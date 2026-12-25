//! Readers and writers.

use super::super::fasta::{self, Genome, Read};
use super::super::io::{Sink, Source};
use super::super::sam::{self, Aligned, Header};
use super::super::seq::{Nuc, Protein, DNA_LETTERS};
use super::super::tables::{self, Bed, Feature, Variant, VcfReader};
use super::glue::*;
use super::seqs::quality;
use monty_vm::native::Host;
use monty_vm::value::{Key, Map, Shape};
use monty_vm::{Error, Result, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const ENTRY: [&str; 3] = ["name", "description", "seq"];
const READ: [&str; 4] = ["name", "description", "seq", "quality"];
const PLACE: [&str; 4] = ["chrom", "start", "end", "strand"];
const ALIGNED: [&str; 10] =
    ["name", "flag", "place", "mapq", "cigar", "mate", "insert", "seq", "quality", "tags"];
const VARIANT: [&str; 11] =
    ["chrom", "start", "end", "id", "ref", "alts", "quality", "filters", "info", "format", "calls"];
const BED: [&str; 7] = ["chrom", "start", "end", "name", "score", "strand", "rest"];
const FEATURE: [&str; 9] = ["chrom", "source", "kind", "start", "end", "score", "strand", "phase", "attributes"];

fn map_of(pairs: &[(String, String)]) -> Result<Value> {
    let mut out = Map::default();
    for (k, v) in pairs {
        out.insert(Key::new(text(k))?, text(v));
    }
    Ok(Value::Map(Rc::new(RefCell::new(out))))
}

fn pairs_of(v: &Value) -> Result<Vec<(String, String)>> {
    let Value::Map(m) = v else { return err("expected a map") };
    m.borrow().iter().map(|(k, v)| Ok((k.0.as_str()?.to_string(), v.as_str()?.to_string()))).collect()
}

fn opt_num(n: Option<f64>) -> Value {
    Value::opt(n.map(Value::Num))
}

fn read_value(shape: &Rc<Shape>, r: Read) -> Value {
    Value::record(shape, vec![text(&r.name), text(&r.description), put_dna(r.seq), Value::object(r.quality)])
}

pub fn read_of(v: &Value) -> Result<Read> {
    let row = Row::new(v)?;
    Ok(Read {
        name: row.text("name")?,
        description: row.opt_text("description")?.unwrap_or_default(),
        seq: dna(&row.get("seq")?)?.clone(),
        quality: quality(&row.get("quality")?)?.clone(),
    })
}

/// Makes records of alignments, sharing one string for each contig's name.
pub struct Placer {
    shape: Rc<Shape>,
    place: Rc<Shape>,
    names: Vec<Value>,
}

impl Placer {
    pub fn new(header: &Header) -> Placer {
        Placer {
            shape: Shape::new(&ALIGNED),
            place: Shape::new(&PLACE),
            names: header.contigs.iter().map(|c| text(&c.0)).collect(),
        }
    }

    pub fn value(&self, r: Aligned) -> Value {
        let spot = |contig: Option<usize>, start: usize, end: usize, reverse: bool| {
            Value::opt(contig.map(|c| {
                Value::record(&self.place, vec![self.names[c].clone(), num(start), num(end), strand(reverse)])
            }))
        };
        let place = spot(r.contig, r.start, r.end(), r.flag & sam::REVERSE != 0);
        // A record gives where its mate starts and not where it ends.
        let mate = spot(r.mate_contig, r.mate_start, r.mate_start + 1, r.flag & 32 != 0);
        let values = vec![
            text(&r.name),
            num(r.flag as usize),
            place,
            num(r.mapq as usize),
            text(&sam::cigar_text(&r.cigar)),
            mate,
            Value::Num(r.insert as f64),
            put_dna(r.seq),
            Value::object(r.quality),
            text(&r.tags),
        ];
        Value::record(&self.shape, values)
    }
}

fn aligned_of(v: &Value, contigs: &HashMap<String, usize>) -> Result<Aligned> {
    let row = Row::new(v)?;
    let spot = |name: &str| -> Result<(Option<usize>, usize)> {
        let Some(place) = row.opt(name) else { return Ok((None, 0)) };
        let place = Row::new(&place)?;
        let chrom = place.text("chrom")?;
        let contig = contigs.get(&chrom).ok_or_else(|| {
            Error::new(format!("'{chrom}' is not in the header"), 0).hint("each contig needs an @SQ line")
        })?;
        Ok((Some(*contig), place.count("start")?))
    };
    let (contig, start) = spot("place")?;
    let (mate_contig, mate_start) = spot("mate")?;
    let cigar = row.text("cigar")?;
    Ok(Aligned {
        name: row.text("name")?,
        flag: row.count("flag")?.min(0xffff) as u16,
        contig,
        start,
        mapq: small(&row.get("mapq")?, "mapq")?,
        cigar: sam::parse_cigar(cigar.as_bytes()).ok_or_else(|| Error::new(format!("'{cigar}' is not a CIGAR"), 0))?,
        mate_contig,
        mate_start,
        insert: row.get("insert")?.as_num()? as i64,
        seq: dna(&row.get("seq")?)?.clone(),
        quality: quality(&row.get("quality")?)?.clone(),
        tags: row.text("tags")?,
    })
}

fn variant_value(shape: &Rc<Shape>, v: Variant) -> Result<Value> {
    let values = vec![
        text(&v.chrom),
        num(v.start),
        num(v.end),
        opt_text(v.id.as_deref()),
        text(&v.reference),
        texts(&v.alts),
        opt_num(v.quality),
        texts(&v.filters),
        map_of(&v.info)?,
        texts(&v.format),
        texts(&v.calls),
    ];
    Ok(Value::record(shape, values))
}

fn variant_of(v: &Value) -> Result<Variant> {
    let row = Row::new(v)?;
    Ok(Variant {
        chrom: row.text("chrom")?,
        start: row.count("start")?,
        end: row.count("end")?,
        id: row.opt_text("id")?,
        reference: row.text("ref")?,
        alts: row.strings("alts")?,
        quality: row.opt_num("quality")?,
        filters: row.strings("filters")?,
        info: pairs_of(&row.get("info")?)?,
        format: row.strings("format")?,
        calls: row.strings("calls")?,
    })
}

fn bed_of(v: &Value) -> Result<Bed> {
    let row = Row::new(v)?;
    Ok(Bed {
        chrom: row.text("chrom")?,
        start: row.count("start")?,
        end: row.count("end")?,
        name: row.opt_text("name")?,
        score: row.opt_num("score")?,
        strand: row.opt_text("strand")?,
        rest: row.opt("rest").map_or(Ok(Vec::new()), |v| strings(&v))?,
    })
}

pub fn feature_of(v: &Value) -> Result<Feature> {
    let row = Row::new(v)?;
    Ok(Feature {
        chrom: row.text("chrom")?,
        source: row.opt_text("source")?,
        kind: row.text("kind")?,
        start: row.count("start")?,
        end: row.count("end")?,
        score: row.opt_num("score")?,
        strand: row.opt_text("strand")?,
        phase: row.opt("phase").map(|v| v.as_count("phase")).transpose()?,
        attributes: pairs_of(&row.get("attributes")?)?,
    })
}

/// The contigs that a SAM header's @SQ lines name.
fn header_of(source: &str) -> Result<Header> {
    let mut contigs = Vec::new();
    for line in source.lines().filter(|l| l.starts_with("@SQ\t")) {
        let field = |key: &str| line.split('\t').find_map(|f| f.strip_prefix(key));
        match (field("SN:"), field("LN:").and_then(|n| n.parse().ok())) {
            (Some(name), Some(length)) => contigs.push((name.to_string(), length)),
            _ => return err(format!("the header line '{line}' wants an SN and an LN")),
        }
    }
    Ok(Header { text: source.to_string(), contigs })
}

pub fn contig_list<'a>(contigs: impl Iterator<Item = (&'a str, usize)>) -> Value {
    Value::list(contigs.map(|(n, len)| record(&["name", "length"], vec![text(n), num(len)])).collect())
}

fn save(host: &mut dyn Host, items: &Value, path: &Value, mut f: impl FnMut(&mut Sink, &Value) -> Result<()>) -> Result<Value> {
    let mut sink = Sink::create(path.as_str()?)?;
    let n = visit(host, items, |v| f(&mut sink, v))?;
    sink.finish()?;
    Ok(n)
}

type BamFile = (sam::Reader, Placer);

pub const NATIVES: &Natives = &[
    ("_open", |_, a| Ok(hold("_Source", Source::open(a[0].as_str()?)?))),
    ("_next_fasta", |_, a| {
        let mut src = held::<Source>(&a[0])?;
        let shape = Shape::new(&ENTRY);
        batch(|| {
            Ok(fasta::next_fasta(&mut src, false)?.map(|e| {
                let seq = put_dna(Nuc::from_codes(&e.symbols));
                Value::record(&shape, vec![text(&e.name), text(&e.description), seq])
            }))
        })
    }),
    ("_next_protein_fasta", |_, a| {
        let mut src = held::<Source>(&a[0])?;
        let shape = Shape::new(&ENTRY);
        batch(|| {
            Ok(fasta::next_fasta(&mut src, true)?.map(|e| {
                let seq = Value::object(Protein::from_letters(e.symbols));
                Value::record(&shape, vec![text(&e.name), text(&e.description), seq])
            }))
        })
    }),
    ("_next_fastq", |_, a| {
        let mut src = held::<Source>(&a[0])?;
        let shape = Shape::new(&READ);
        batch(|| Ok(fasta::next_fastq(&mut src)?.map(|r| read_value(&shape, r))))
    }),
    ("_next_bed", |_, a| {
        let mut src = held::<Source>(&a[0])?;
        let shape = Shape::new(&BED);
        batch(|| {
            Ok(tables::next_bed(&mut src)?.map(|b| {
                let (name, strand) = (opt_text(b.name.as_deref()), opt_text(b.strand.as_deref()));
                let row = vec![text(&b.chrom), num(b.start), num(b.end), name, opt_num(b.score), strand, texts(&b.rest)];
                Value::record(&shape, row)
            }))
        })
    }),
    ("_next_gff", |_, a| {
        let mut src = held::<Source>(&a[0])?;
        let shape = Shape::new(&FEATURE);
        batch(|| {
            let Some(f) = tables::next_feature(&mut src)? else { return Ok(None) };
            let row = vec![
                text(&f.chrom),
                opt_text(f.source.as_deref()),
                text(&f.kind),
                num(f.start),
                num(f.end),
                opt_num(f.score),
                opt_text(f.strand.as_deref()),
                Value::opt(f.phase.map(num)),
                map_of(&f.attributes)?,
            ];
            Ok(Some(Value::record(&shape, row)))
        })
    }),
    ("_open_bam", |_, a| {
        let reader = sam::Reader::open(a[0].as_str()?)?;
        let placer = Placer::new(&reader.header);
        Ok(hold::<BamFile>("_Bam", (reader, placer)))
    }),
    ("_next_bam", |_, a| {
        let mut file = held::<BamFile>(&a[0])?;
        let (reader, placer) = &mut *file;
        batch(|| Ok(reader.next()?.map(|r| placer.value(r))))
    }),
    ("bam_header", |_, a| Ok(text(&sam::Reader::open(a[0].as_str()?)?.header.full_text()))),
    ("_open_vcf", |_, a| Ok(hold("_Vcf", VcfReader::open(a[0].as_str()?)?))),
    ("_next_vcf", |_, a| {
        let mut file = held::<VcfReader>(&a[0])?;
        let shape = Shape::new(&VARIANT);
        batch(|| file.next()?.map(|v| variant_value(&shape, v)).transpose())
    }),
    ("vcf_header", |_, a| Ok(text(&VcfReader::open(a[0].as_str()?)?.text))),
    ("vcf_samples", |_, a| Ok(texts(&VcfReader::open(a[0].as_str()?)?.samples))),
    ("_put_fasta", |host, a| {
        let width = a[2].as_count("a width")?;
        save(host, &a[0], &a[1], |sink, v| {
            let row = Row::new(v)?;
            let letters = dna(&row.get("seq")?)?.letters(DNA_LETTERS);
            fasta::write_fasta(sink, &row.text("name")?, &row.opt_text("description")?.unwrap_or_default(), &letters, width)
        })
    }),
    ("_put_protein_fasta", |host, a| {
        let width = a[2].as_count("a width")?;
        save(host, &a[0], &a[1], |sink, v| {
            let row = Row::new(v)?;
            let letters = row.get("seq")?.downcast::<Protein>()?.text();
            fasta::write_fasta(sink, &row.text("name")?, &row.opt_text("description")?.unwrap_or_default(), &letters, width)
        })
    }),
    ("_put_fastq", |host, a| save(host, &a[0], &a[1], |sink, v| fasta::write_fastq(sink, &read_of(v)?))),
    ("_put_bed", |host, a| save(host, &a[0], &a[1], |sink, v| tables::write_bed(sink, &bed_of(v)?))),
    ("_put_gff", |host, a| {
        let path = a[1].as_str()?;
        let gtf = path.trim_end_matches(".gz").trim_end_matches(".bgz").ends_with(".gtf");
        let mut first = !gtf;
        save(host, &a[0], &a[1], |sink, v| {
            if std::mem::take(&mut first) {
                sink.write(b"##gff-version 3\n")?;
            }
            tables::write_feature(sink, &feature_of(v)?, gtf)
        })
    }),
    ("_put_bam", |host, a| {
        let mut out = sam::Writer::create(a[1].as_str()?, header_of(a[2].as_str()?)?)?;
        let index = out.header().index().into_iter().map(|(n, i)| (n.to_string(), i)).collect();
        let n = visit(host, &a[0], |v| out.write(&aligned_of(v, &index)?))?;
        out.finish()?;
        Ok(n)
    }),
    ("_put_vcf", |host, a| {
        let samples = strings(&a[2])?;
        let mut sink = Sink::create(a[1].as_str()?)?;
        sink.write(tables::vcf_header(a[3].as_str()?, &samples).as_bytes())?;
        let n = visit(host, &a[0], |v| {
            let v = variant_of(v)?;
            if v.calls.len() != samples.len() {
                let message = format!("the variant at {}:{} has {} calls for {} samples", v.chrom, v.start, v.calls.len(), samples.len());
                return err(message);
            }
            tables::write_variant(&mut sink, &v)
        })?;
        sink.finish()?;
        Ok(n)
    }),
    ("tag", |_, a| {
        let row = Row::new(&a[0])?;
        let tags = row.text("tags")?;
        Ok(opt_text(sam::tag(&tags, a[1].as_str()?)))
    }),
    ("genome", |_, a| Ok(hold("Genome", Genome::open(a[0].as_str()?)?))),
    ("contigs", |_, a| {
        let g = held::<Genome>(&a[0])?;
        Ok(contig_list(g.contigs.iter().map(|c| (c.name.as_str(), c.length))))
    }),
    ("fetch", |_, a| {
        let (start, end) = (a[2].as_count("a start")?, a[3].as_count("an end")?);
        held::<Genome>(&a[0])?.fetch(a[1].as_str()?, start, end).map(put_dna)
    }),
    ("chromosome", |_, a| {
        let mut g = held::<Genome>(&a[0])?;
        let name = a[1].as_str()?;
        let length = g.contig(name)?.length;
        g.fetch(name, 0, length).map(put_dna)
    }),
    ("write_index", |_, a| Ok(text(&held::<Genome>(&a[0])?.write_index()?))),
    ("sam_header", |_, a| {
        let g = held::<Genome>(&a[0])?;
        let contigs = g.contigs.iter().map(|c| (c.name.clone(), c.length)).collect();
        Ok(text(&Header { text: "@HD\tVN:1.6\tSO:unknown\n".into(), contigs }.full_text()))
    }),
];
